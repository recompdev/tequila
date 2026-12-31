// a53a7977fe762268, compute. Shade an 8x8 probe and fill its folded atlas border.
// BINDS: 450b4f6d387f2093
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Gis -Qstrip_reflect -Fo a53a7977fe762268.compute.dxil shaders/native/a53a7977fe762268.compute.hlsl
// Each wave owns 32 logical texels. The near and far paths may both run
// for one probe. Group votes choose which stages to enter while per-lane
// selects retain the original inactive values between stages.
// Numbered values track the form-0 register handoffs, including the bits
// preserved on masked lanes. Keep the explicit MADs and the tap order.

cbuffer Roots : register(b0) { uint4 roots[3]; }

cbuffer Constants5 : register(b133, space1) { float4 constants5[4096]; }
cbuffer Constants3 : register(b131, space1) { float4 constants3[4096]; }
cbuffer Constants0 : register(b128, space1) { float4 constants0[4096]; }
cbuffer Constants1 : register(b129, space1) { float4 constants1[4096]; }
cbuffer Constants4 : register(b132, space1) { float4 constants4[4096]; }
cbuffer Constants2 : register(b130, space1) { float4 constants2[4096]; }

SamplerState filter0 : register(s0);
SamplerState filter1 : register(s1);
SamplerState filter2 : register(s2);
SamplerState filter3 : register(s3);
SamplerComparisonState filter4 : register(s4);
SamplerState filter5 : register(s5);
SamplerState filter6 : register(s6);

ByteAddressBuffer params0 : register(t128, space1);
ByteAddressBuffer descriptors : register(t252, space1);
ByteAddressBuffer params1 : register(t129, space1);
ByteAddressBuffer params3 : register(t131, space1);
ByteAddressBuffer params5 : register(t133, space1);
ByteAddressBuffer params2 : register(t130, space1);
ByteAddressBuffer params4 : register(t132, space1);

ByteAddressBuffer probeData : register(t2, space2);
Buffer<float4> probeQueue : register(t44, space2);
Buffer<float4> probeTable : register(t14, space2);
Buffer<float4> values25 : register(t25, space2);
Texture2D<float4> probeHits : register(t45, space2);
Texture2D<float4> image39 : register(t39, space2);
Buffer<float4> values11 : register(t11, space2);
Texture2D<float4> image12 : register(t12, space2);
Texture2D<float4> image18 : register(t18, space2);
ByteAddressBuffer data4 : register(t4, space2);
Texture2DArray<float4> layers13 : register(t13, space2);
Buffer<float4> values15 : register(t15, space2);
Texture2D<float4> image17 : register(t17, space2);
Texture2D<float4> image41 : register(t41, space2);
Texture2D<float4> image34 : register(t34, space2);
Texture2D<float4> image43 : register(t43, space2);
Buffer<float4> values10 : register(t10, space2);
Texture2D<float4> image20 : register(t20, space2);
Texture2D<float4> image38 : register(t38, space2);
Texture2D<float4> image35 : register(t35, space2);
Texture2D<float4> image36 : register(t36, space2);
Texture2D<float4> image30 : register(t30, space2);
Texture2D<float4> image29 : register(t29, space2);
Texture2D<float4> image31 : register(t31, space2);
Texture2D<float4> image28 : register(t28, space2);
Texture1D<float4> ramp21 : register(t21, space2);
Texture2D<float4> image8 : register(t8, space2);
ByteAddressBuffer data0 : register(t0, space2);
ByteAddressBuffer data1 : register(t1, space2);
ByteAddressBuffer data3 : register(t3, space2);
ByteAddressBuffer data6 : register(t6, space2);
ByteAddressBuffer data5 : register(t5, space2);
Texture2DArray<float4> layers46 : register(t46, space2);
Texture2D<float4> image42 : register(t42, space2);
Texture2D<float4> image37 : register(t37, space2);
Texture2D<float4> image40 : register(t40, space2);
Texture2D<float4> image16 : register(t16, space2);
Texture2D<float4> image22 : register(t22, space2);
Texture2D<float4> image24 : register(t24, space2);
Texture3D<uint4> lightMasks : register(t9, space2);
Buffer<float4> lightTable : register(t7, space2);
Texture2DArray<float4> layers23 : register(t23, space2);
TextureCube<float4> cube26 : register(t26, space2);
TextureCube<float4> cube27 : register(t27, space2);
Texture2D<float4> image32 : register(t32, space2);
Texture2D<float4> image19 : register(t19, space2);
TextureCube<float4> cube33 : register(t33, space2);

RWTexture2D<float4> probeAtlas : register(u0, space2);
RWBuffer<float4> updateScores : register(u1, space2);

// The low product deliberately wraps. Accumulating the high half from
// 16-bit limbs also works on the original shader's 32-bit feature set.
uint highProduct(uint a, uint b)
{
    uint loA = a & 65535u, hiA = a >> 16u;
    uint loB = b & 65535u, hiB = b >> 16u;
    uint crossA = hiA * loB + ((loA * loB) >> 16u);
    uint crossB = loA * hiB + (crossA & 65535u);
    return hiA * hiB + (crossA >> 16u) + (crossB >> 16u);
}

// Record rows are 16-byte aligned. The original clamps each component
// address independently. At the limit all components alias word zero.
float3 readRow3(ByteAddressBuffer records, uint address)
{
    const uint limit = 0x7fffffc0u;
    float3 row = asfloat(records.Load3(min(address, limit)));
    return select(address >= limit, row.xxx, row);
}

float4 readRow4(ByteAddressBuffer records, uint address)
{
    const uint limit = 0x7fffffc0u;
    float4 row = asfloat(records.Load4(min(address, limit)));
    return select(address >= limit, row.xxxx, row);
}

// Each volume occupies nine 16-byte rows. The origin, flags and basis
// start at rows 0, 1 and 5 respectively. Transform in the same multiply
// then MAD order for both mask slices and all three lighting paths.
float3 toVolumeSpace(ByteAddressBuffer records, uint bias, uint row, float3 position, out uint flags)
{
    uint origin = bias + ((row + 1443u) << 4u);
    uint basis = bias + ((row + 1448u) << 4u);
    float3 delta = position - readRow3(records, origin);
    flags = records.Load(min(origin + 28u, 0x7fffffc0u));
    float3 axisX = readRow3(records, basis);
    float3 axisY = readRow3(records, basis + 16u);
    float3 axisZ = readRow3(records, basis + 32u);
    float4 shape = readRow4(records, basis + 48u);
    float3 q = mad(axisZ, delta.z, mad(axisY, delta.y, axisX * delta.x));

    // Keep the ordered comparisons and the zero overrides on all three
    // quotients. A zero numerator can coincide with a zero denominator.
    float b = mad(-shape.z, q.y, mad(shape.y, q.z, 1.0f));
    float c = select(or(shape.z < 0.0f, shape.z > 0.0f), shape.z, 0.0001f);
    float t = sqrt(mad(4.0f * q.y, c, b * b)) - b;
    precise float yProduct = t * rcp(c + c);
    float y = select(t == 0.0f, 0.0f, yProduct);
    precise float zProduct = q.z * rcp(mad(y, shape.z, 1.0f));
    float z = select(q.z == 0.0f, 0.0f, zProduct);
    float divisor = mad(shape.x, z, mad(y, shape.w, 1.0f));
    precise float xProduct = q.x * rcp(divisor);
    float x = select(q.x == 0.0f, 0.0f, xProduct);
    return float3(x, y, z);
}

// Keep the original 201-word budget. Each rendezvous has its own pair
// of slots, with a second pair for consecutive iterations of the same
// mask loop. The intervening rendezvous protects the previous read, so
// a second sync after the read is unnecessary. Words 199 and 200 retain
// the two update scores until the atlas writes are complete.
groupshared uint sharedWords[201];

uint mergeWaves(uint wave, uint slot, uint partial)
{
    if (WaveIsFirstLane())
        sharedWords[slot + wave] = partial;
    GroupMemoryBarrierWithGroupSync();
    return partial | sharedWords[slot + (wave ^ 1u)];
}

// Transport two independent predicates in the low bits. Keep the two
// exits distinct: the payload after a failed lower-bound test differs
// from the payload after a failed upper-bound test.
uint votePair(uint wave, uint slot, bool first, bool second)
{
    uint flags = uint(first) | (uint(second) << 1u);
    return mergeWaves(wave, slot, WaveActiveBitOr(flags));
}

bool anyInProbe(uint wave, uint slot, bool predicate)
{
    return mergeWaves(wave, slot, uint(WaveActiveAnyTrue(predicate))) != 0u;
}

// The union only starts a scan if at least one contributing lane exists.
// Every contributor then removes exactly the same low bit from this
// union. Carry that mask uniformly without broadcasting the first
// contributor's copy at each step. Per-lane payloads remain separate.
uint combinedMask(uint wave, uint slot, uint iteration, uint bits)
{
    return mergeWaves(wave, slot + 2u * (iteration & 1u), WaveActiveBitOr(bits));
}

struct TraceProbeRecordsResult
{
    uint v1929, v1930;
    float v1931, v1932;
    uint v1933, v1934, v1935, v1936, v1937, v1938, v1939;
    uint v1940, v1941;
    float v1942;
    uint v1943, v1944, v1945, v1946, v1947, v1948, v1949;
    uint v1950, v1951, v1952, v1953, v1954, v1955, v1956;
    uint v1957, v1958, v1959, v1960, v1961, v1962, v1963;
    float v1964;
    uint v1965;
};

TraceProbeRecordsResult traceProbeRecords(
    uint dataBias, uint2 gridSize, float v424, float v426, float exposure, float v530, uint v531,
    uint v532, uint hitTag, uint v766, uint v770, float v798, float v800, float v802, float v804,
    uint v902, uint v903, uint cascadeFlags, float2 traceParams)
{
    TraceProbeRecordsResult result;
    // Traverse the probe records and refine candidate hits.
    float v954 = abs(v424);
    float v955 = abs(v426);
    float v957 = min(v954, v955);
    uint v959 = mad(0x00c083c5u, (v903 & 0x00ffffffu), 0x3c6ef35fu);
    uint v962 = mad(0x00c083c5u, (v766 & 0x00ffffffu), 0x3c6ef35fu);
    float v966 = asfloat(v531);
    float v969 = sqrt((1.0f - abs(v798)));
    precise float v970 = v957 * rcp((5.421011e-20f + max(v954, v955)));
    float v972 = select((v957 == 0.0f), 0.0f, v970);
    uint v974 = mad(0x00c083c5u, (v902 & 0x00ffffffu), 0x3c6ef35fu);
    float4 v975 = constants3[2u];
    uint v979 = v962 & 0x00ffffffu;
    uint v980 = mad((v959 & 0x00ffffffu), v979, v974);
    float v983 = asfloat(probeData.Load((1000u + dataBias)));
    float v986 = asfloat(probeData.Load((1600u + dataBias)));
    float v988 = mad(mad(v972, -0.025139097f, 0.041903883f), v972, 0.08817707f);
    uint v989 = v980 & 0x00ffffffu;
    uint v990 = mad(v989, v979, v959);
    float4 v993 = asfloat(probeData.Load4((1668u + dataBias)));
    float v996 = v993.z;
    float v997 = v993.w;
    uint v1000 = mad(v989, (v990 & 0x00ffffffu), v962);
    float v1003 = mad(mad(v988, v972, -0.24733374f), v972, 0.0061572017f);
    uint v1005 = (v990 >> 12u) ^ v990;
    float v1006 = mad(v975.y, (1.0f - v966), v966);
    float v1007 = v975.y * (1.0f - v530);
    float v1008 = mad(v1003, v972, 0.63622653f);
    uint v1009 = (v1000 >> 12u) ^ v1000;
    uint v1013 = v1009 & 0x00ffffffu;
    uint v1015 = mad(v1005, v1013, ((v980 >> 12u) ^ v980)) & 0x00ffffffu;
    float v1017 = mad(v983, v426, v804);
    float v1018 = select((v954 < v955), mad((-v1008), v972, 0.99999595f), mad(v1008, v972, 4.0675855e-06f));
    float v1019 = -v1018;
    float v1020 = mad(v969, v1019, v969);
    float v1021 = mad(v1019, v969, 1.0f);
    uint v1022 = mad(v1015, v1013, v1005) & 0x00ffffffu;
    uint v1023 = mad(v1015, v1022, v1009);
    float v1024 = mad(v983, v424, v802);
    float v1025 = v1018 * v969;
    float v1026 = mad(v983, v798, v800);
    uint v1028 = asuint(mad(v986, v1024, v993.x));
    uint v1030 = asuint(mad(v986, v1017, v993.y));
    uint v1032 = 0u;
    float v1033 = v996;
    float v1034 = v997;
    uint v1035 = 0u;
    uint v1036 = v1030;
    uint v1037 = v1028;

    float v1038, v1039, v1042;
    [loop] while (true)
    {
        v1038 = mad(v1034, v1026, v1033);
        v1039 = asfloat(v1037);
        v1042 = asfloat(v1036);
        bool v1047 = or((abs(v1042) >= 1.0f), (abs(v1039) >= 1.0f));

        uint v1058;
        if (or((abs(v1038) >= 1.0f), v1047))
        {
            uint v1056 = select(((cascadeFlags + 0xffffffffu) > v1035), 0xffffffffu, 0u);
            v1058 = v1056;
        }
        else
        {
            v1058 = 0u;
        }
        uint v1060 = v1032 + 1u;
        if (!and((0xffffffffu == v1058), (v1060 < 4096u))) break;
        uint v1897 = v1035 + 1u;
        uint v1898 = v1897 << 4u;
        float v1904 = asfloat(probeData.Load(1600u + v1898 + dataBias));
        float4 v1908 = asfloat(probeData.Load4(1668u + v1898 + dataBias));
        float v1914 = v1908.z;
        float v1919 = v1908.w;
        uint v1922 = asuint(mad(v1904, v1024, v1908.x));
        uint v1924 = asuint(mad(v1904, v1017, v1908.y));
        v1032 = v1060;
        v1033 = v1914;
        v1034 = v1919;
        v1035 = v1897;
        v1036 = v1924;
        v1037 = v1922;
    }
    bool v1064 = 0.0f > v798;
    uint v1072 = select(v1064, asuint(v1021), asuint(v1020)) ^ (0x80000000u & v902);
    float v1082 = 5.9604645e-08f * float((0x00ffffffu & v1023));
    float v1090 = max(asfloat((0x7fffffffu & v1037)), asfloat((0x7fffffffu & v1036)));
    float v1091 = max(v1090, asfloat((0x7fffffffu & asuint(v1038))));
    float v1092 = v1007 + v530;
    uint v1093 = select(v1064, asuint((1.0f - v1020)), asuint(v1025));
    float v1102 = float(gridSize.x);
    float inv1102 = rcp(v1102);
    float v1103 = float(gridSize.y);
    float inv1103 = rcp(v1103);
    float v1108 = max(0.0f, mad(v1102, mad(v1042, 0.5f, 0.5f), -0.5f));
    float v1109 = max(0.0f, mad(v1102, mad(v1039, 0.5f, 0.5f), -0.5f));
    float v1110 = max(0.0f, mad(v1103, mad(v1038, 0.5f, 0.5f), -0.5f));
    float v1111 = frac(v1108);
    float v1113 = select((v1111 >= 1.0f), 0.99999994f, v1111);
    float v1114 = frac(v1109);
    float v1116 = select((v1114 >= 1.0f), 0.99999994f, v1114);
    float v1117 = floor(v1108);
    bool v1118 = (5.9604645e-08f * float(v1022)) < v1113;
    bool v1119 = (5.9604645e-08f * float(v1015)) < v1116;
    float v1120 = frac(v1110);
    float v1122 = select((v1120 >= 1.0f), 0.99999994f, v1120);
    uint v1123 = select(v1119, 1u, 0u);
    bool v1124 = v1082 < v1122;
    uint v1127 = 1u ^ v1123;
    float v1130 = (select(v1118, 1.0f, 0.0f) - v1113) * v426;
    float v1132 = select(v1124, 1.0f, 0.0f) - v1122;
    float v1133 = mad((select(v1119, 1.0f, 0.0f) - v1116), v424, v1130);
    uint v1136 = select((0.0f > mad(v1132, v798, v1133)), v1127, v1123);
    uint v1140 = select(v1118, 1u, 0u);
    float v1141 = mad(v1132, v798, mad((float(v1136) - v1116), v424, v1130));
    uint v1142 = 1u ^ v1140;
    bool v1143 = 0.0f > v1141;
    uint v1144 = select(v1143, v1142, v1140);
    uint v1145 = select(v1143, v1123, v1136);
    float v1151 = mad((float(v1145) - v1116), v424, ((float(v1144) - v1113) * v426));
    bool v1153 = 0.0f > mad(v1132, v798, v1151);
    uint v1154 = select(v1153, v1140, v1144);
    uint v1155 = select(v1153, v1123, v1145);
    bool v1157 = select(v1153, (!v1124), v1124);
    float v1165 = mad((float(v1155) - v1116), v424, ((float(v1154) - v1113) * v426));
    float v1167 = mad((select(v1157, 1.0f, 0.0f) - v1122), v798, v1165);
    bool v1168 = 0.0f > v1167;
    uint v1169 = select(v1124, 1u, 0u);
    uint v1170 = select(v1168, v1142, v1154);
    uint v1171 = select(v1168, v1127, v1155);
    uint v1172 = select(v1168, v1169, select(v1157, 1u, 0u));
    uint v1173 = 1u ^ v1169;
    float v1179 = float(v1172) - v1122;
    uint v1180 = asuint(v1179);
    float v1182 = mad((float(v1171) - v1116), v424, ((float(v1170) - v1113) * v426));
    bool v1184 = 0.0f > mad(v1179, v798, v1182);
    uint v1185 = select(v1184, v1140, v1170);
    uint v1186 = select(v1184, v1127, v1171);
    uint v1187 = select(v1184, v1173, v1172);
    float v1188 = asfloat(v532);
    float v1192 = float(v1187);
    uint v1193 = asuint(v1192);
    float v1199 = mad(v975.y, (1.0f - v1188), v1188);
    float v1200 = mad((float(int(v1186)) - v1116), v424, ((float(v1185) - v1113) * v426));
    uint v1201 = uint(float(v1035));
    uint v1202 = v1093 ^ (0x80000000u & v903);
    float v1203 = mad((v1192 - v1122), v798, v1200);
    uint v1204 = asuint(v1203);
    bool v1205 = (cascadeFlags + 0xffffffffu) == v1201;
    float v1206 = floor(v1109);
    bool v1207 = 0.0f > v1203;
    float v1208 = floor(v1110);
    uint v1209 = select(v1207, v1142, v1185);
    uint v1210 = select(v1207, v1123, v1186);
    uint v1211 = select(v1207, v1173, v1187);

    uint v1859, v1860;
    float v1861;
    uint v1862, v1863, v1864, v1865, v1866, v1867;
    uint v1868, v1869, v1870, v1871, v1872, v1873;
    uint v1874, v1875, v1876, v1877, v1878, v1879;
    uint v1880, v1881, v1882;
    float v1883;
    uint v1884;
    if (!(1.0f > select(v1205, v1091, 0.0f)))
    {
        uint v1852 = asuint(v1109);
        uint v1853 = asuint(v1110);
        uint v1854 = asuint(v1117);
        uint v1855 = asuint(v1206);
        uint v1856 = select(v1205, asuint(v1091), 0u);
        uint v1857 = asuint(v1208);
        v1859 = v770;
        v1860 = 0u;
        v1861 = 0.0f;
        v1862 = v1857;
        v1863 = v1855;
        v1864 = v1072;
        v1865 = v1202;
        v1866 = v1201;
        v1867 = v1854;
        v1868 = 0u;
        v1869 = v1852;
        v1870 = v1853;
        v1871 = v1173;
        v1872 = v1123;
        v1873 = v1186;
        v1874 = v1856;
        v1875 = v1142;
        v1876 = v1187;
        v1877 = v1204;
        v1878 = v1193;
        v1879 = v1180;
        v1880 = 0u;
        v1881 = 0u;
        v1882 = 0u;
        v1883 = 0.0f;
        v1884 = 0u;
    }
    else
    {
        uint v1215 = uint(int(v1206));
        uint v1216 = uint(int(v1117));
        uint v1218 = gridSize.x + 0xffffffffu;
        uint v1219 = uint(int(v1208));
        uint v1222 = gridSize.y + 0xffffffffu;
        uint v1223 = uint(min(0, int(v1218)));
        uint v1224 = uint(max(0, int(v1218)));
        uint v1226 = uint(max(int(v1223), int(uint(min(int(v1224), int((v1210 + v1215)))))));
        uint v1228 = uint(max(int(v1223), int(uint(min(int(v1224), int((v1209 + v1216)))))));
        uint v1233 = uint(min(0, int(v1222)));
        uint v1234 = uint(max(0, int(v1222)));
        uint v1236 = uint(max(int(v1233), int(uint(min(int(v1234), int((v1211 + v1219)))))));
        uint v1237 = ((gridSize.x * v1201) * gridSize.x) * gridSize.y;
        uint v1240 = ((gridSize.y * v1228) + v1236) + ((gridSize.y * v1226) * gridSize.x);
        float4 v1243 = values11[min((v1240 + v1237), 0x07ffffffu)];
        uint v1245 = asuint(v1243.x);
        bool v1249 = or((1u == ((v1245 >> 29u) & 1u)), (0xffffffffu == v1245));

        uint v1484, v1485, v1486, v1487, v1488, v1489;
        uint v1490, v1491, v1492, v1493, v1494, v1495;
        uint v1496, v1497, v1498;
        // The center and all eight neighbor taps use the same cascade transform.
        uint v1252 = v1201 << 4u;
        uint v1267 = 0x7fffffc0u - dataBias;
        float4 v1270 = asfloat(probeData.Load4((min((1508u + v1252), v1267) + dataBias)));
        float v1278 = asfloat(probeData.Load((min((1440u + v1252), v1267) + dataBias)));
        if (v1249)
        {
            v1484 = v1245;
            v1485 = 0u;
            v1486 = 0u;
            v1487 = 0u;
            v1488 = v1226;
            v1489 = v1228;
            v1490 = 0u;
            v1491 = v1236;
            v1492 = v1187;
            v1493 = v1204;
            v1494 = v1193;
            v1495 = v1180;
            v1496 = 0u;
            v1497 = 0u;
            v1498 = 0u;
        }
        else
        {
            precise float v1261 = (0.5f + float(v1228)) * inv1102;
            precise float v1262 = (0.5f + float(v1226)) * inv1102;
            precise float v1280 = (0.5f + float(v1236)) * inv1103;
            float v1282 = mad(v1278, mad(v1261, 2.0f, -1.0f), v1270.y);
            float v1283 = mad(v1278, mad(v1262, 2.0f, -1.0f), v1270.x);
            float v1285 = v1282 - v1017;
            float v1286 = v1283 - v1024;
            float v1287 = mad(v1270.w, mad(v1280, 2.0f, -1.0f), v1270.z);
            float v1288 = v1282 - v804;
            float v1289 = v1283 - v802;
            float v1291 = v1287 - v1026;
            float v1292 = v1287 - v800;
            float v1294 = mad(v1291, v1291, mad(v1286, v1286, (v1285 * v1285)));
            float v1295 = rsqrt(v1294);
            float v1296 = sqrt(v1294);
            float v1297 = -v1295;
            precise float v1298 = v1285 * v1297;
            float v1300 = select((v1285 == 0.0f), 0.0f, v1298);
            precise float v1302 = v1286 * v1297;
            float v1304 = select((v1286 == 0.0f), 0.0f, v1302);
            precise float v1306 = v1291 * v1295;
            float v1308 = select((v1291 == 0.0f), 0.0f, v1306);
            float v1309 = abs(v1304);
            float v1310 = abs(v1300);
            float v1312 = min(v1309, v1310);
            precise float v1318 = v1312 * rcp((5.421011e-20f + max(v1309, v1310)));
            float v1320 = select((v1312 == 0.0f), 0.0f, v1318);
            float v1331 = mad(mad(v1320, -0.025139097f, 0.041903883f), v1320, 0.08817707f);
            float v1333 = mad(mad(v1331, v1320, -0.24733374f), v1320, 0.0061572017f);
            float v1336 = mad(v1333, v1320, 0.63622653f);
            float v1337 = sqrt((1.0f - abs(v1308)));
            bool v1345 = -0.0f < v1308;
            float v1346 = select((v1309 < v1310), mad((-v1336), v1320, 0.99999595f), mad(v1336, v1320, 4.0675855e-06f));
            float v1347 = -v1346;
            float v1348 = mad(v1337, v1347, v1337);
            float v1358 = float((1u | (10u * (127u & v1245))));
            float v1359 = float((1u | (10u * ((v1245 >> 7u) & 1023u))));
            uint v1360 = select(v1345, asuint(mad(v1347, v1337, 1.0f)), asuint(v1348));
            uint v1361 = select(v1345, asuint((1.0f - v1348)), asuint((v1346 * v1337)));
            uint v1366 = v1361 ^ (0x80000000u & asuint(v1300));
            uint v1367 = select((0u == (4u & (v1245 >> 29u))), ((v1245 >> 17u) & 4095u), 8189u);
            float v1368 = asfloat((v1360 ^ (0x80000000u & asuint(v1304))));
            float v1370 = asfloat(v1366);
            float v1372 = traceParams.x * mad(4.0f, v1368, (4.0f + v1358));
            float v1373 = traceParams.y * mad(4.0f, v1370, (4.0f + v1359));
            float4 v1378 = image12.GatherRed(filter1, float2(v1372, v1373));
            float v1386 = traceParams.y * (mad(asfloat(v1202), 4.0f, 4.0f) + v1359);
            float v1387 = traceParams.x * (mad(asfloat(v1072), 4.0f, 4.0f) + v1358);
            float v1389 = mad(v1292, v1292, mad(v1289, v1289, (v1288 * v1288)));
            float v1390 = rsqrt(v1389);
            float4 v1391 = image18.SampleLevel(filter1, float2(v1387, v1386), 0.0f);
            precise float v1395 = v1390 * v1288;
            precise float v1398 = v1390 * v1289;
            float v1401 = select((v1288 == 0.0f), 0.0f, v1395) * v426;
            float v1402 = mad(select((v1289 == 0.0f), 0.0f, v1398), v424, v1401);
            float v1412 = frac(mad(v1368, 4.0f, 3.5f));
            float v1414 = select((v1412 >= 1.0f), 0.99999994f, v1412);
            float v1415 = mad(v1370, 4.0f, 3.5f);
            float v1417 = select((abs(v1378.x) >= v1296), 1.0f, 0.0f);
            float v1418 = select((abs(v1378.y) >= v1296), 1.0f, 0.0f) - v1417;
            float v1420 = select((abs(v1378.w) >= v1296), 1.0f, 0.0f);
            float v1421 = select((abs(v1378.z) >= v1296), 1.0f, 0.0f) - v1420;
            float v1422 = mad(v1414, v1418, v1417);
            float v1423 = mad(v1421, v1414, v1420);
            precise float v1424 = v1390 * v1292;
            float v1427 = frac(v1415);
            float v1431 = mad(select((v1292 == 0.0f), 0.0f, v1424), v798, v1402);
            float v1432 = exposure * v1391.z;
            float v1433 = mad((v1422 - v1423), select((v1427 >= 1.0f), 0.99999994f, v1427), v1423);
            float v1434 = max(0.0f, v1431);
            float v1435 = exposure * v1391.x;
            float v1436 = max(0.0f, v1433);
            float v1437 = exposure * v1391.y;
            float v1438 = v1436 * v1434;
            bool v1439 = 8191u == hitTag;

            uint v1450;
            if (v1439)
            {
                bool v1446 = or(and((8189u != v1367), (0u != v1367)), (v1438 == 0.0f));
                uint v1448 = asuint(select(v1446, 0.0f, v1438));
                v1450 = v1448;
            }
            else
            {
                v1450 = v1367;
            }
            uint v1451 = asuint(v1292);
            uint v1452 = asuint(v1390);
            uint v1453 = asuint(v1391.x);
            uint v1454 = asuint(v1391.z);
            uint v1455 = asuint(v1415);
            uint v1456 = asuint(v1422);
            uint v1457 = asuint(v1431);
            uint v1458 = asuint(v1432);
            uint v1459 = asuint(v1434);
            uint v1460 = asuint(v1435);
            uint v1461 = asuint(v1436);
            uint v1462 = asuint(v1437);
            uint v1467 = select(v1439, v1450, select((v1450 == hitTag), 0x3f800000u, 0u));
            float v1469 = asfloat(v1467);
            float v1471 = select(v1439, v1469, (v1438 * v1469));
            bool v1473 = and((!v1439), (8190u == hitTag));
            float v1475 = select(v1473, v1438, v1471);
            uint v1480 = asuint(((24.999998f * (v1475 * v1475)) * v1475));
            uint v1481 = select((0.2f > v1475), v1480, select(v1473, asuint(v1438), asuint(v1471)));
            v1484 = v1480;
            v1485 = v1458;
            v1486 = v1462;
            v1487 = v1460;
            v1488 = v1459;
            v1489 = v1453;
            v1490 = v1481;
            v1491 = v1454;
            v1492 = v1461;
            v1493 = v1457;
            v1494 = v1451;
            v1495 = v1456;
            v1496 = v1452;
            v1497 = v1455;
            v1498 = v1366;
        }

        uint v1818, v1819, v1820, v1821, v1822, v1823;
        uint v1824, v1825, v1826, v1827, v1828, v1829;
        uint v1830, v1831, v1832, v1833, v1834, v1835;
        float v1836;
        uint v1837;
        if (!(0.01f > asfloat(v1490)))
        {
            v1818 = v1072;
            v1819 = v1202;
            v1820 = v1201;
            v1821 = v1484;
            v1822 = v1485;
            v1823 = v1486;
            v1824 = v1487;
            v1825 = v1488;
            v1826 = v1489;
            v1827 = v1490;
            v1828 = v1491;
            v1829 = v1492;
            v1830 = v1493;
            v1831 = v1494;
            v1832 = v1495;
            v1833 = v1496;
            v1834 = v1497;
            v1835 = v1498;
            v1836 = 0.0f;
            v1837 = 0u;
        }
        else
        {
            float v1504 = mad(asfloat(v1072), 4.0f, 4.0f);
            float v1506 = mad(asfloat(v1202), 4.0f, 4.0f);
            bool v1507 = 8191u == hitTag;
            bool v1508 = 8190u == hitTag;
            uint v1509 = 1508u + v1252;
            uint v1511 = 0u;
            uint v1512 = 0u;
            uint v1513 = v1485;
            uint v1514 = v1486;
            uint v1515 = v1487;
            uint v1516 = v1488;
            uint v1517 = v1489;
            uint v1518 = v1490;
            uint v1519 = v1491;
            uint v1520 = v1492;
            uint v1521 = v1493;
            uint v1522 = v1494;
            uint v1523 = v1495;
            uint v1524 = v1496;
            uint v1525 = v1497;
            uint v1526 = v1498;
            float v1527 = 0.0f;
            uint v1528 = 0u;

            uint v1787, v1788, v1789, v1790, v1791, v1792;
            uint v1793, v1794, v1795, v1796, v1797, v1798;
            uint v1799, v1800;
            float v1801;
            uint v1802;
            [loop] while (true)
            {
                uint v1529 = v1512 >> 2u;
                uint v1530 = (v1512 >> 1u) & 1u;
                uint v1531 = v1512 & 1u;
                bool v1536 = or((v1531 != v1211), or((v1530 != v1209), (v1529 != v1210)));
                if (v1536)
                {
                    uint v1542 = uint(max(int(v1223), int(uint(min(int(v1224), int((v1529 + v1215)))))));
                    uint v1544 = uint(max(int(v1223), int(uint(min(int(v1224), int((v1530 + v1216)))))));
                    uint v1549 = uint(max(int(v1233), int(uint(min(int(v1234), int((v1531 + v1219)))))));
                    uint v1552 = ((gridSize.y * v1544) + v1549) + ((gridSize.y * v1542) * gridSize.x);
                    float4 v1555 = values11[min((v1552 + v1237), 0x07ffffffu)];
                    uint v1557 = asuint(v1555.x);
                    uint v1558 = v1557 >> 29u;
                    bool v1562 = or((1u == ((v1557 >> 29u) & 1u)), (0xffffffffu == v1557));
                    if (v1562)
                    {
                        v1787 = 0u;
                        v1788 = 0u;
                        v1789 = 0u;
                        v1790 = v1557;
                        v1791 = v1558;
                        v1792 = 0u;
                        v1793 = v1542;
                        v1794 = v1544;
                        v1795 = v1549;
                        v1796 = v1522;
                        v1797 = v1523;
                        v1798 = v1524;
                        v1799 = v1525;
                        v1800 = v1526;
                        v1801 = v1527;
                        v1802 = v1528;
                    }
                    else
                    {
                        precise float v1571 = (0.5f + float(v1544)) * inv1102;
                        precise float v1572 = (0.5f + float(v1542)) * inv1102;
                        precise float v1576 = (0.5f + float(v1549)) * inv1103;
                        float v1600 = mad(v1270.w, mad(v1576, 2.0f, -1.0f), v1270.z);
                        float v1601 = mad(v1278, mad(v1571, 2.0f, -1.0f), v1270.y);
                        float v1602 = mad(v1278, mad(v1572, 2.0f, -1.0f), v1270.x);
                        float v1604 = v1600 - v1026;
                        float v1605 = v1601 - v1017;
                        float v1606 = v1602 - v1024;
                        float v1607 = v1601 - v804;
                        float v1608 = v1602 - v802;
                        float v1609 = v1600 - v800;
                        float v1612 = mad(v1604, v1604, mad(v1606, v1606, (v1605 * v1605)));
                        float v1613 = rsqrt(v1612);
                        float v1614 = sqrt(v1612);
                        float v1615 = -v1613;
                        precise float v1616 = v1605 * v1615;
                        float v1618 = select((v1605 == 0.0f), 0.0f, v1616);
                        precise float v1620 = v1606 * v1615;
                        float v1622 = select((v1606 == 0.0f), 0.0f, v1620);
                        precise float v1624 = v1604 * v1613;
                        float v1626 = select((v1604 == 0.0f), 0.0f, v1624);
                        float v1627 = abs(v1622);
                        float v1628 = abs(v1618);
                        float v1630 = min(v1627, v1628);
                        precise float v1633 = v1630 * rcp((5.421011e-20f + max(v1627, v1628)));
                        float v1635 = select((v1630 == 0.0f), 0.0f, v1633);
                        float v1640 = mad(mad(v1635, -0.025139097f, 0.041903883f), v1635, 0.08817707f);
                        float v1642 = mad(mad(v1640, v1635, -0.24733374f), v1635, 0.0061572017f);
                        float v1645 = mad(v1642, v1635, 0.63622653f);
                        float v1646 = sqrt((1.0f - abs(v1626)));
                        bool v1653 = -0.0f < v1626;
                        float v1654 = select((v1627 < v1628), mad((-v1645), v1635, 0.99999595f), mad(v1645, v1635, 4.0675855e-06f));
                        float v1655 = -v1654;
                        float v1656 = mad(v1646, v1655, v1646);
                        float v1666 = float((1u | (10u * (127u & v1557))));
                        float v1667 = float((1u | (10u * ((v1557 >> 7u) & 1023u))));
                        uint v1668 = select(v1653, asuint(mad(v1655, v1646, 1.0f)), asuint(v1656));
                        uint v1669 = select(v1653, asuint((1.0f - v1656)), asuint((v1654 * v1646)));
                        uint v1673 = v1668 ^ (0x80000000u & asuint(v1622));
                        float v1676 = asfloat(v1673);
                        float v1678 = asfloat((v1669 ^ (0x80000000u & asuint(v1618))));
                        float v1681 = traceParams.x * mad(4.0f, v1676, (4.0f + v1666));
                        float v1682 = traceParams.y * mad(4.0f, v1678, (4.0f + v1667));
                        float4 v1685 = image12.GatherRed(filter1, float2(v1681, v1682));
                        float v1690 = traceParams.y * (v1506 + v1667);
                        float v1692 = mad(v1609, v1609, mad(v1608, v1608, (v1607 * v1607)));
                        float v1693 = rsqrt(v1692);
                        float4 v1694 = image18.SampleLevel(filter1, float2((traceParams.x * (v1504 + v1666)), v1690), 0.0f);
                        precise float v1698 = v1693 * v1607;
                        precise float v1701 = v1693 * v1608;
                        float v1704 = select((v1607 == 0.0f), 0.0f, v1698) * v426;
                        float v1705 = mad(select((v1608 == 0.0f), 0.0f, v1701), v424, v1704);
                        float v1706 = frac(mad(v1678, 4.0f, 3.5f));
                        float v1718 = frac(mad(v1676, 4.0f, 3.5f));
                        float v1720 = select((v1718 >= 1.0f), 0.99999994f, v1718);
                        float v1722 = select((abs(v1685.x) >= v1614), 1.0f, 0.0f);
                        float v1723 = select((abs(v1685.y) >= v1614), 1.0f, 0.0f) - v1722;
                        float v1725 = select((abs(v1685.w) >= v1614), 1.0f, 0.0f);
                        float v1726 = select((abs(v1685.z) >= v1614), 1.0f, 0.0f) - v1725;
                        float v1727 = mad(v1720, v1723, v1722);
                        float v1728 = mad(v1726, v1720, v1725);
                        precise float v1729 = v1693 * v1609;
                        float v1733 = mad(select((v1609 == 0.0f), 0.0f, v1729), v798, v1705);
                        float v1734 = mad((v1727 - v1728), select((v1706 >= 1.0f), 0.99999994f, v1706), v1728);
                        float v1738 = exposure * v1694.x;
                        float v1741 = exposure * v1694.z;
                        float v1742 = max(0.0f, v1734) * max(0.0f, v1733);
                        uint v1743 = select((0u == (4u & v1558)), ((v1557 >> 17u) & 4095u), 8189u);
                        float v1744 = exposure * v1694.y;

                        uint v1755;
                        if (v1507)
                        {
                            bool v1751 = or(and((8189u != v1743), (0u != v1743)), (v1742 == 0.0f));
                            uint v1753 = asuint(select(v1751, 0.0f, v1742));
                            v1755 = v1753;
                        }
                        else
                        {
                            v1755 = v1743;
                        }
                        uint v1756 = asuint(v1609);
                        uint v1757 = asuint(v1694.x);
                        uint v1758 = asuint(v1694.y);
                        uint v1759 = asuint(v1694.z);
                        uint v1760 = asuint(v1723);
                        uint v1761 = asuint(v1726);
                        uint v1762 = asuint(v1727);
                        uint v1763 = asuint(v1734);
                        uint v1764 = asuint(v1738);
                        uint v1765 = asuint(v1741);
                        uint v1767 = asuint(v1744);
                        uint v1771 = select(v1507, v1755, select((v1755 == hitTag), 0x3f800000u, 0u));
                        float v1772 = asfloat(v1771);
                        float v1774 = select(v1507, v1772, (v1742 * v1772));
                        bool v1776 = and((!v1507), v1508);
                        uint v1777 = select(v1776, asuint(v1742), asuint(v1774));
                        float v1778 = select(v1776, v1742, v1774);
                        uint v1783 = asuint(((24.999998f * (v1778 * v1778)) * v1778));
                        uint v1784 = select((0.2f > v1778), v1783, v1777);
                        v1787 = v1765;
                        v1788 = v1767;
                        v1789 = v1764;
                        v1790 = v1783;
                        v1791 = v1777;
                        v1792 = v1784;
                        v1793 = v1763;
                        v1794 = v1761;
                        v1795 = v1760;
                        v1796 = v1757;
                        v1797 = v1758;
                        v1798 = v1759;
                        v1799 = v1756;
                        v1800 = v1762;
                        v1801 = v1693;
                        v1802 = v1673;
                    }
                }
                else
                {
                    v1787 = v1513;
                    v1788 = v1514;
                    v1789 = v1515;
                    v1790 = v1516;
                    v1791 = v1517;
                    v1792 = v1518;
                    v1793 = v1519;
                    v1794 = v1520;
                    v1795 = v1521;
                    v1796 = v1522;
                    v1797 = v1523;
                    v1798 = v1524;
                    v1799 = v1525;
                    v1800 = v1526;
                    v1801 = v1527;
                    v1802 = v1528;
                }
                uint v1803 = v1512 + 1u;
                uint v1809 = v1511 + 1u;
                bool v1811 = and((!or((v1803 > 7u), (0.01f <= asfloat(v1792)))), (v1809 < 4096u));
                if (!v1811) break;
                v1511 = v1809;
                v1512 = v1803;
                v1513 = v1787;
                v1514 = v1788;
                v1515 = v1789;
                v1516 = v1790;
                v1517 = v1791;
                v1518 = v1792;
                v1519 = v1793;
                v1520 = v1794;
                v1521 = v1795;
                v1522 = v1796;
                v1523 = v1797;
                v1524 = v1798;
                v1525 = v1799;
                v1526 = v1800;
                v1527 = v1801;
                v1528 = v1802;
            }
            uint v1813 = asuint(v1504);
            uint v1814 = asuint(v1506);
            uint v1815 = 1428u + v1252;
            v1818 = v1813;
            v1819 = v1814;
            v1820 = v1815;
            v1821 = v1509;
            v1822 = v1787;
            v1823 = v1788;
            v1824 = v1789;
            v1825 = v1790;
            v1826 = v1791;
            v1827 = v1792;
            v1828 = v1793;
            v1829 = v1794;
            v1830 = v1795;
            v1831 = v1796;
            v1832 = v1797;
            v1833 = v1798;
            v1834 = v1799;
            v1835 = v1800;
            v1836 = v1801;
            v1837 = v1802;
        }
        bool v1839 = 0.01f < asfloat(v1827);
        uint v1840 = select(v1839, 0x3f800000u, 0u);
        float v1841 = select(v1839, 1.0f, 0.0f);
        uint v1844 = asuint((v1841 * asfloat(v1824)));
        float v1846 = v1841 * asfloat(v1823);
        uint v1849 = asuint((v1841 * asfloat(v1822)));
        v1859 = v1840;
        v1860 = v1849;
        v1861 = v1846;
        v1862 = v1219;
        v1863 = v1237;
        v1864 = v1818;
        v1865 = v1819;
        v1866 = v1820;
        v1867 = v1821;
        v1868 = v1844;
        v1869 = v1822;
        v1870 = v1823;
        v1871 = v1824;
        v1872 = v1825;
        v1873 = v1826;
        v1874 = v1827;
        v1875 = v1828;
        v1876 = v1829;
        v1877 = v1830;
        v1878 = v1831;
        v1879 = v1832;
        v1880 = v1833;
        v1881 = v1834;
        v1882 = v1835;
        v1883 = v1836;
        v1884 = v1837;
    }
    uint v1885 = asuint(v1026);
    uint v1886 = asuint(v1092);
    uint v1887 = asuint(v1102);
    uint v1888 = asuint(v1103);
    uint v1889 = asuint(v1199);
    float v1890 = v1861 * v1006;
    float v1892 = asfloat(v1868) * v1199;
    uint v1895 = asuint((asfloat(v1860) * v1092));
    result.v1929 = v1859;
    result.v1930 = v1895;
    result.v1931 = v1890;
    result.v1932 = v1892;
    result.v1933 = v1885;
    result.v1934 = v1887;
    result.v1935 = v1888;
    result.v1936 = v1886;
    result.v1937 = v1889;
    result.v1938 = v1210;
    result.v1939 = v1209;
    result.v1940 = v1211;
    result.v1941 = v1860;
    result.v1942 = v1861;
    result.v1943 = v1862;
    result.v1944 = v1863;
    result.v1945 = v1864;
    result.v1946 = v1865;
    result.v1947 = v1866;
    result.v1948 = v1867;
    result.v1949 = v1868;
    result.v1950 = v1869;
    result.v1951 = v1870;
    result.v1952 = v1871;
    result.v1953 = v1872;
    result.v1954 = v1873;
    result.v1955 = v1874;
    result.v1956 = v1875;
    result.v1957 = v1876;
    result.v1958 = v1877;
    result.v1959 = v1878;
    result.v1960 = v1879;
    result.v1961 = v1880;
    result.v1962 = v1881;
    result.v1963 = v1882;
    result.v1964 = v1883;
    result.v1965 = v1884;
    return result;
}

struct RefinePrimaryHitResult
{
    uint v3305, v3306, v3307, v3308, v3309, v3310, v3311;
    uint v3312, v3313, v3314, v3315, v3316, v3317, v3318;
    uint v3319, v3320, v3321, v3322, v3323, v3324, v3325;
    uint v3326;
};

RefinePrimaryHitResult refinePrimaryHit(
    uint4 dispatchWords, uint dataBias, uint2 gridSize, float exposure, uint hitTag, bool v769, bool v926,
    float2 traceParams, uint v1929, bool v1980, float v1984, float v1986, float v1988, float v2010,
    float v2012, float v2017, uint v2244, float v2285, float v2287, float v2294, uint v2297, uint v2316,
    uint v2363, uint v2374, uint v2385, uint v2390, uint v2392, uint v2394, bool v2398, float inv2266,
    float inv2270)
{
    RefinePrimaryHitResult result;
    uint v2403 = uint(int(v2287));
    uint v2404 = uint(int(v2285));
    uint v2406 = gridSize.x + 0xffffffffu;
    uint v2409 = gridSize.y + 0xffffffffu;
    uint v2410 = uint(min(0, int(v2406)));
    uint v2411 = uint(max(0, int(v2406)));
    uint v2413 = uint(max(int(v2410), int(uint(min(int(v2411), int((v2394 + v2403)))))));
    uint v2414 = uint(int(v2294));
    uint v2416 = uint(max(int(v2410), int(uint(min(int(v2411), int((v2392 + v2404)))))));
    uint v2421 = uint(min(0, int(v2409)));
    uint v2422 = uint(max(0, int(v2409)));
    uint v2424 = uint(max(int(v2421), int(uint(min(int(v2422), int((v2390 + v2414)))))));
    uint v2425 = ((gridSize.x * v2374) * gridSize.x) * gridSize.y;
    uint v2428 = ((gridSize.y * v2416) + v2424) + ((gridSize.y * v2413) * gridSize.x);
    float4 v2431 = values11[min((v2428 + v2425), 0x07ffffffu)];
    uint v2433 = asuint(v2431.x);
    uint v2434 = v2433 >> 29u;
    bool v2439 = or((1u == ((v2433 >> 29u) & 1u)), or((0xffffffffu == v2433), v2398));

    uint v2806, v2807, v2808, v2809, v2810, v2811;
    uint v2812, v2813, v2814, v2815, v2816, v2817;
    uint v2818, v2819;
    if (v2439)
    {
        v2806 = v2434;
        v2807 = v2413;
        v2808 = v2416;
        v2809 = v2424;
        v2810 = v2297;
        v2811 = v2363;
        v2812 = v2316;
        v2813 = 0u;
        v2814 = 0u;
        v2815 = 0u;
        v2816 = 0u;
        v2817 = 0u;
        v2818 = 0u;
        v2819 = 0u;
    }
    else
    {
        uint v2441 = 0x0001ffffu & v2433;
        uint v2442 = v2374 << 4u;
        precise float v2453 = (0.5f + float(v2416)) * inv2266;
        precise float v2454 = (0.5f + float(v2413)) * inv2266;
        float v2455 = 1.0233277f * v1988;
        float v2456 = 0.8580852f * v1986;
        precise float v2458 = (0.5f + float(v2424)) * inv2270;
        uint v2460 = 0x7fffffc0u - dataBias;
        float4 v2463 = asfloat(probeData.Load4((min((1508u + v2442), v2460) + dataBias)));
        float v2471 = asfloat(probeData.Load((min((1440u + v2442), v2460) + dataBias)));
        uint v2473 = v2441 * 56u;
        uint v2476 = (dispatchWords.y >> 20u) & 12u;
        uint2 v2478 = data4.Load2(((v2473 + 48u) + v2476));
        uint4 v2483 = data4.Load4(((v2473 + 32u) + v2476));
        float v2499 = mad(v2471, mad(v2453, 2.0f, -1.0f), v2463.y) - v2017;
        float v2500 = mad(v2471, mad(v2454, 2.0f, -1.0f), v2463.x) - v2010;
        float v2501 = mad(v2463.w, mad(v2458, 2.0f, -1.0f), v2463.z);
        float v2503 = v2501 - v2012;
        float v2505 = mad(v2503, v2503, mad(v2500, v2500, (v2499 * v2499)));
        float v2506 = rsqrt(v2505);
        float v2507 = -v2506;
        precise float v2508 = v2499 * v2507;
        bool v2509 = v2499 == 0.0f;
        float v2510 = select(v2509, 0.0f, v2508);
        precise float v2512 = v2500 * v2507;
        bool v2513 = v2500 == 0.0f;
        float v2514 = select(v2513, 0.0f, v2512);
        precise float v2516 = v2503 * v2506;
        float v2518 = select((v2503 == 0.0f), 0.0f, v2516);
        float v2519 = abs(v2514);
        float v2520 = abs(v2510);
        float v2522 = min(v2519, v2520);
        precise float v2528 = v2522 * rcp((5.421011e-20f + max(v2519, v2520)));
        float v2530 = select((v2522 == 0.0f), 0.0f, v2528);
        float v2536 = mad(mad(v2530, -0.025139097f, 0.041903883f), v2530, 0.08817707f);
        float v2538 = mad(mad(v2536, v2530, -0.24733374f), v2530, 0.0061572017f);
        float v2541 = mad(v2538, v2530, 0.63622653f);
        float v2542 = sqrt((1.0f - abs(v2518)));
        uint4 v2547 = data4.Load4((v2473 + v2476));
        bool v2552 = select(v926, v1980, true);
        bool v2553 = and((v2519 < v2520), v2552);
        float v2557 = select(v2553, mad((-v2541), v2530, 0.99999595f), mad(v2541, v2530, 4.0675855e-06f));
        float v2558 = -v2557;
        float v2559 = mad(v2542, v2558, v2542);
        uint4 v2565 = data4.Load4(((v2473 + 16u) + v2476));
        float v2576 = float((1u | (10u * (127u & v2433))));
        float v2577 = float((1u | (10u * (v2441 >> 7u))));
        bool v2578 = and((-0.0f < v2518), v2552);
        uint v2579 = select(v2578, asuint(mad(v2558, v2542, 1.0f)), asuint(v2559));
        uint v2580 = select(v2578, asuint((1.0f - v2559)), asuint((v2557 * v2542)));
        float v2585 = asfloat((v2579 ^ (0x80000000u & asuint(v2514))));
        float v2587 = asfloat((v2580 ^ (0x80000000u & asuint(v2510))));
        float v2590 = traceParams.x * mad(4.0f, v2585, (4.0f + v2576));
        float v2591 = traceParams.y * mad(4.0f, v2587, (4.0f + v2577));
        float v2592 = frac(mad(v2587, 4.0f, 3.5f));
        float4 v2595 = image12.GatherRed(filter1, float2(v2590, v2591));
        float v2606 = 1.0233277f * v1984;
        float v2607 = 1.0233277f * v1986;
        float v2608 = traceParams.x * (mad(asfloat(v2244), 4.0f, 4.0f) + v2576);
        float v2609 = traceParams.y * (mad(asfloat(v2385), 4.0f, 4.0f) + v2577);
        float4 v2610 = image18.SampleLevel(filter1, float2(v2608, v2609), 0.0f);
        float v2622 = mad(f16tof32(v2547.w), v2606, (f16tof32(v2547.y) * 0.88622755f));
        float v2625 = mad(f16tof32((v2547.y >> 16u)), v2607, (f16tof32(v2547.x) * 0.88622755f));
        float v2628 = mad(f16tof32((v2547.z >> 16u)), v2606, (f16tof32((v2547.x >> 16u)) * 0.88622755f));
        float v2634 = mad(f16tof32((v2547.w >> 16u)), v2607, v2628);
        float v2639 = v2456 * v1988;
        float v2641 = mad(f16tof32(v2565.x), v2455, mad(f16tof32(v2547.z), v2606, v2625));
        float v2644 = mad(f16tof32((v2565.x >> 16u)), v2455, v2634);
        float v2647 = mad(f16tof32((v2565.y >> 16u)), v2607, mad(f16tof32(v2565.y), v2455, v2622));
        float v2649 = 0.4290426f * mad(v1986, v1986, (-(v1984 * v1984)));
        float v2654 = mad(f16tof32((v2565.z >> 16u)), v2639, v2644);
        float v2657 = (0.8580852f * v1984) * v1988;
        float v2658 = 3.4641016f * v2471;
        float v2661 = mad(f16tof32((v2565.w >> 16u)), v2649, mad(f16tof32(v2565.z), v2639, v2641));
        float v2662 = v2456 * v1984;
        float v2666 = mad(f16tof32((v2483.x >> 16u)), v2657, v2654);
        float v2668 = mad(f16tof32(v2483.y), v2657, mad(f16tof32(v2565.w), v2639, v2647));
        precise float v2671 = v2658 * inv2266;
        float v2673 = select((v2658 == 0.0f), 0.0f, v2671);
        float v2674 = mad((v1988 * v1988), 0.7431249f, -0.24770829f);
        float v2677 = mad(f16tof32((v2483.y >> 16u)), v2649, v2666);
        float v2681 = mad(f16tof32(v2483.z), v2662, mad(f16tof32(v2483.x), v2657, v2661));
        float v2684 = mad(f16tof32((v2483.z >> 16u)), v2662, v2677);
        float v2687 = mad(f16tof32((v2483.w >> 16u)), v2649, mad(f16tof32(v2483.w), v2662, v2668));
        float v2690 = min(abs(v2595.w), v2673);
        float v2696 = min(abs(v2595.x), v2673);
        float v2701 = mad(f16tof32((v2478.x >> 16u)), v2674, v2684);
        float v2704 = frac(mad(v2585, 4.0f, 3.5f));
        float v2706 = select((v2704 >= 1.0f), 0.99999994f, v2704);
        precise float v2709 = v2506 * v2499;
        float v2711 = max(0.0f, mad(f16tof32(v2478.x), v2674, v2681));
        float v2713 = mad((min(abs(v2595.y), v2673) - v2696), v2706, v2696);
        float v2714 = mad((min(abs(v2595.z), v2673) - v2690), v2706, v2690);
        float v2715 = max(0.0f, mad(f16tof32(v2478.y), v2674, v2687));
        precise float v2722 = v2506 * v2500;
        precise float v2725 = log2((exposure * max(0.0f, v2701))) * 0.5f;
        float v2726 = mad((v2713 - v2714), select((v2592 >= 1.0f), 0.99999994f, v2592), v2714);
        float v2727 = exposure * v2610.z;
        float v2728 = exposure * v2610.y;
        float v2729 = mad(select(v2513, 0.0f, v2722), v1986, (select(v2509, 0.0f, v2709) * v1984));
        precise float v2731 = log2((exposure * v2715)) * 0.5f;
        float v2733 = exposure * v2610.x;
        precise float v2736 = log2((exposure * v2711)) * 0.5f;
        float v2739 = max(0.0f, mad(v2518, v1988, v2729));
        float v2740 = select(and((v2726 >= sqrt(v2505)), v2552), 1.0f, 0.0f);
        uint v2742 = select(and((0u == (4u & v2434)), v2552), ((v2433 >> 17u) & 4095u), 8189u);
        float v2743 = v2740 * v2739;
        bool v2744 = 8191u == hitTag;
        bool v2745 = select(v2744, v2398, true);

        uint v2764;
        if (v2745)
        {
            v2764 = v2742;
        }
        else
        {
            bool v2747 = 0u != v2742;
            bool v2748 = 8189u != v2742;
            bool v2749 = select(v926, v769, true);
            float v2752 = asfloat(v1929);
            float v2755 = select(and(v2748, and(v2747, v2749)), (v2743 * v2752), asfloat(v2742));
            float v2760 = select(select(and(v2748, v2747), false, v2749), (v2743 * (1.0f - v2752)), v2755);
            uint v2761 = asuint(v2760);
            v2764 = v2761;
        }
        uint v2765 = asuint(v2610.x);
        uint v2766 = asuint(v2610.z);
        uint v2767 = asuint(v2725);
        uint v2768 = asuint(v2727);
        uint v2769 = asuint(v2728);
        uint v2770 = asuint(v2731);
        uint v2771 = asuint(v2733);
        uint v2772 = asuint(v2736);
        uint v2773 = asuint(v2739);
        uint v2775 = asuint(exp2(v2731));
        uint v2777 = asuint(exp2(v2725));
        uint v2780 = asuint(exp2(v2736));
        bool v2783 = select(v2744, false, select(v926, v769, true));
        bool v2784 = select(v2744, false, v2552);
        uint v2786 = select(and((v2764 == hitTag), v2784), 0x3f800000u, 0u);
        float v2789 = asfloat(select(v2783, v2786, v2764));
        float v2791 = select(v2783, (v2743 * v2789), v2789);
        bool v2794 = and(v2783, and((8190u == hitTag), v2784));
        uint v2795 = select(v2794, asuint(v2743), asuint(v2791));
        float v2796 = select(v2794, v2743, v2791);
        uint v2801 = asuint(((24.999998f * (v2796 * v2796)) * v2796));
        uint v2803 = select(and((0.2f > v2796), v2552), v2801, v2795);
        v2806 = v2795;
        v2807 = v2772;
        v2808 = v2767;
        v2809 = v2770;
        v2810 = v2773;
        v2811 = v2765;
        v2812 = v2766;
        v2813 = v2775;
        v2814 = v2777;
        v2815 = v2780;
        v2816 = v2768;
        v2817 = v2769;
        v2818 = v2771;
        v2819 = v2803;
    }
    bool v2822 = select((0.01f > asfloat(v2819)), v2398, true);

    uint v3248, v3249, v3250, v3251, v3252, v3253;
    uint v3254, v3255, v3256, v3257, v3258, v3259;
    uint v3260, v3261, v3262, v3263, v3264;
    if (v2822)
    {
        v3248 = v2244;
        v3249 = v2374;
        v3250 = v2385;
        v3251 = v2806;
        v3252 = v2807;
        v3253 = v2808;
        v3254 = v2809;
        v3255 = v2810;
        v3256 = v2811;
        v3257 = v2812;
        v3258 = v2813;
        v3259 = v2814;
        v3260 = v2815;
        v3261 = v2816;
        v3262 = v2817;
        v3263 = v2818;
        v3264 = v2819;
    }
    else
    {
        float v2826 = 0.8580852f * v1986;
        uint v2828 = v2374 << 4u;
        float v2831 = v2826 * v1988;
        float v2832 = mad((v1988 * v1988), 0.7431249f, -0.24770829f);
        float v2833 = 1.0233277f * v1984;
        float v2834 = 1.0233277f * v1988;
        float v2835 = 1.0233277f * v1986;
        float v2836 = (0.8580852f * v1984) * v1988;
        float v2837 = v2826 * v1984;
        float v2838 = 0.4290426f * mad(v1986, v1986, (-(v1984 * v1984)));
        float v2840 = mad(asfloat(v2244), 4.0f, 4.0f);
        float v2842 = mad(asfloat(v2385), 4.0f, 4.0f);
        uint v2843 = 1508u + v2828;
        bool v2844 = 8191u == hitTag;
        bool v2845 = 8190u == hitTag;
        float v2846 = asfloat(v1929);
        float v2847 = 1.0f - v2846;
        uint v2849 = 0u;
        uint v2850 = 0u;
        uint v2851 = v2813;
        uint v2852 = v2814;
        uint v2853 = v2815;
        uint v2854 = v2816;
        uint v2855 = v2817;
        uint v2856 = v2818;
        uint v2857 = v2819;

        uint v3219, v3220, v3221, v3222, v3223, v3224;
        uint v3225;
        // Leave masked lanes out of the fetch. Only the neighbor index changes in the loop.
        uint v2910 = 0x7fffffc0u - dataBias;
        float4 v2913 = asfloat(probeData.Load4((min(v2843, v2910) + dataBias)));
        float v2921 = asfloat(probeData.Load((min((v2828 + 1440u), v2910) + dataBias)));
        [loop] while (true)
        {
            uint v2858 = v2850 >> 2u;
            uint v2859 = (v2850 >> 1u) & 1u;
            uint v2860 = v2850 & 1u;
            bool v2865 = or((v2860 != v2390), or((v2859 != v2392), (v2858 != v2394)));
            if (v2865)
            {
                uint v2871 = uint(max(int(v2410), int(uint(min(int(v2411), int((v2858 + v2403)))))));
                uint v2873 = uint(max(int(v2410), int(uint(min(int(v2411), int((v2859 + v2404)))))));
                uint v2878 = uint(max(int(v2421), int(uint(min(int(v2422), int((v2860 + v2414)))))));
                uint v2881 = ((gridSize.y * v2873) + v2878) + ((gridSize.y * v2871) * gridSize.x);
                float4 v2884 = values11[min((v2881 + v2425), 0x07ffffffu)];
                uint v2886 = asuint(v2884.x);
                bool v2890 = or((1u == ((v2886 >> 29u) & 1u)), (0xffffffffu == v2886));
                if (v2890)
                {
                    v3219 = 0u;
                    v3220 = 0u;
                    v3221 = 0u;
                    v3222 = 0u;
                    v3223 = 0u;
                    v3224 = 0u;
                    v3225 = 0u;
                }
                else
                {
                    uint v2893 = 0x0001ffffu & v2886;
                    precise float v2903 = (0.5f + float(v2873)) * inv2266;
                    precise float v2904 = (0.5f + float(v2871)) * inv2266;
                    precise float v2908 = (0.5f + float(v2878)) * inv2270;
                    float v2935 = mad(v2921, mad(v2903, 2.0f, -1.0f), v2913.y) - v2017;
                    float v2936 = mad(v2921, mad(v2904, 2.0f, -1.0f), v2913.x) - v2010;
                    float v2937 = mad(v2913.w, mad(v2908, 2.0f, -1.0f), v2913.z);
                    float v2939 = v2937 - v2012;
                    float v2941 = mad(v2939, v2939, mad(v2936, v2936, (v2935 * v2935)));
                    float v2942 = rsqrt(v2941);
                    float v2943 = -v2942;
                    precise float v2944 = v2935 * v2943;
                    bool v2945 = v2935 == 0.0f;
                    float v2946 = select(v2945, 0.0f, v2944);
                    precise float v2948 = v2936 * v2943;
                    bool v2949 = v2936 == 0.0f;
                    float v2950 = select(v2949, 0.0f, v2948);
                    precise float v2952 = v2939 * v2942;
                    float v2954 = select((v2939 == 0.0f), 0.0f, v2952);
                    float v2955 = abs(v2950);
                    float v2956 = abs(v2946);
                    float v2958 = min(v2955, v2956);
                    precise float v2961 = v2958 * rcp((5.421011e-20f + max(v2955, v2956)));
                    float v2963 = select((v2958 == 0.0f), 0.0f, v2961);
                    float v2968 = mad(mad(v2963, -0.025139097f, 0.041903883f), v2963, 0.08817707f);
                    float v2970 = mad(mad(v2968, v2963, -0.24733374f), v2963, 0.0061572017f);
                    float v2973 = mad(v2970, v2963, 0.63622653f);
                    float v2974 = sqrt((1.0f - abs(v2954)));
                    uint v2978 = v2893 * 56u;
                    uint v2980 = (dispatchWords.y >> 20u) & 12u;
                    uint4 v2982 = data4.Load4((v2978 + v2980));
                    bool v2989 = -0.0f < v2954;
                    float v2990 = select((v2955 < v2956), mad((-v2973), v2963, 0.99999595f), mad(v2973, v2963, 4.0675855e-06f));
                    float v2991 = -v2990;
                    float v2992 = mad(v2974, v2991, v2974);
                    uint4 v3004 = data4.Load4(((v2978 + 16u) + v2980));
                    float v3009 = float((1u | (10u * (127u & v2886))));
                    float v3010 = float((1u | (10u * (v2893 >> 7u))));
                    uint v3011 = select(v2989, asuint(mad(v2991, v2974, 1.0f)), asuint(v2992));
                    uint v3012 = select(v2989, asuint((1.0f - v2992)), asuint((v2990 * v2974)));
                    uint4 v3019 = data4.Load4(((v2978 + 32u) + v2980));
                    float v3025 = asfloat((v3011 ^ (0x80000000u & asuint(v2950))));
                    float v3027 = asfloat((v3012 ^ (0x80000000u & asuint(v2946))));
                    float v3030 = traceParams.x * mad(4.0f, v3025, (4.0f + v3009));
                    float v3031 = traceParams.y * mad(4.0f, v3027, (4.0f + v3010));
                    float4 v3032 = image12.GatherRed(filter1, float2(v3030, v3031));
                    uint2 v3039 = data4.Load2(((v2978 + 48u) + v2980));
                    float v3043 = traceParams.y * (v2842 + v3010);
                    float4 v3044 = image18.SampleLevel(filter1, float2((traceParams.x * (v2840 + v3009)), v3043), 0.0f);
                    float v3056 = mad(f16tof32(v2982.w), v2833, (f16tof32(v2982.y) * 0.88622755f));
                    float v3059 = mad(f16tof32((v2982.y >> 16u)), v2835, (f16tof32(v2982.x) * 0.88622755f));
                    float v3062 = mad(f16tof32((v2982.z >> 16u)), v2833, (f16tof32((v2982.x >> 16u)) * 0.88622755f));
                    float v3067 = mad(f16tof32((v2982.w >> 16u)), v2835, v3062);
                    float v3068 = 3.4641016f * v2921;
                    float v3073 = mad(f16tof32(v3004.x), v2834, mad(f16tof32(v2982.z), v2833, v3059));
                    float v3076 = mad(f16tof32((v3004.x >> 16u)), v2834, v3067);
                    precise float v3077 = v3068 * inv2266;
                    float v3079 = select((v3068 == 0.0f), 0.0f, v3077);
                    float v3082 = mad(f16tof32((v3004.y >> 16u)), v2835, mad(f16tof32(v3004.y), v2834, v3056));
                    float v3087 = mad(f16tof32((v3004.z >> 16u)), v2831, v3076);
                    float v3092 = mad(f16tof32((v3004.w >> 16u)), v2838, mad(f16tof32(v3004.z), v2831, v3073));
                    float v3095 = mad(f16tof32((v3019.x >> 16u)), v2836, v3087);
                    float v3097 = mad(f16tof32(v3019.y), v2836, mad(f16tof32(v3004.w), v2831, v3082));
                    float v3102 = mad(f16tof32((v3019.y >> 16u)), v2838, v3095);
                    float v3106 = mad(f16tof32(v3019.z), v2837, mad(f16tof32(v3019.x), v2836, v3092));
                    float v3109 = mad(f16tof32((v3019.z >> 16u)), v2837, v3102);
                    float v3111 = min(abs(v3032.w), v3079);
                    float v3114 = mad(f16tof32((v3019.w >> 16u)), v2838, mad(f16tof32(v3019.w), v2837, v3097));
                    float v3120 = min(abs(v3032.x), v3079);
                    float v3123 = mad(f16tof32((v3039.x >> 16u)), v2832, v3109);
                    float v3128 = frac(mad(v3025, 4.0f, 3.5f));
                    float v3130 = select((v3128 >= 1.0f), 0.99999994f, v3128);
                    precise float v3133 = v2942 * v2935;
                    float v3136 = max(0.0f, mad(f16tof32(v3039.x), v2832, v3106));
                    float v3137 = mad((min(abs(v3032.y), v3079) - v3120), v3130, v3120);
                    float v3138 = mad((min(abs(v3032.z), v3079) - v3111), v3130, v3111);
                    float v3140 = max(0.0f, mad(f16tof32(v3039.y), v2832, v3114));
                    float v3143 = frac(mad(v3027, 4.0f, 3.5f));
                    precise float v3148 = v2942 * v2936;
                    float v3152 = mad((v3137 - v3138), select((v3143 >= 1.0f), 0.99999994f, v3143), v3138);
                    precise float v3154 = log2((exposure * max(0.0f, v3123))) * 0.5f;
                    float v3155 = mad(select(v2949, 0.0f, v3148), v1986, (select(v2945, 0.0f, v3133) * v1984));
                    precise float v3158 = log2((exposure * v3136)) * 0.5f;
                    precise float v3162 = log2((exposure * v3140)) * 0.5f;
                    float v3165 = exposure * v3044.y;
                    float v3167 = exposure * v3044.z;
                    uint v3168 = select((0u == (4u & (v2886 >> 29u))), ((v2886 >> 17u) & 4095u), 8189u);
                    float v3169 = exposure * v3044.x;
                    float v3170 = select((v3152 >= sqrt(v2941)), 1.0f, 0.0f) * max(0.0f, mad(v2954, v1988, v3155));
                    bool v3171 = select(v2844, v2398, true);

                    uint v3188;
                    if (v3171)
                    {
                        v3188 = v3168;
                    }
                    else
                    {
                        bool v3173 = 0u != v3168;
                        bool v3174 = 8189u != v3168;
                        bool v3175 = select(v926, v769, true);
                        float v3180 = select(and(v3174, and(v3173, v3175)), (v3170 * v2846), asfloat(v3168));
                        float v3184 = select(select(and(v3174, v3173), false, v3175), (v3170 * v2847), v3180);
                        uint v3185 = asuint(v3184);
                        v3188 = v3185;
                    }
                    uint v3189 = asuint(v3165);
                    uint v3191 = asuint(exp2(v3158));
                    uint v3192 = asuint(v3167);
                    uint v3193 = asuint(v3169);
                    uint v3196 = asuint(exp2(v3162));
                    uint v3198 = asuint(exp2(v3154));
                    uint v3201 = select(v3171, select((v3188 == hitTag), 0x3f800000u, 0u), v3188);
                    float v3202 = asfloat(v3201);
                    float v3204 = select(v3171, (v3170 * v3202), v3202);
                    bool v3208 = and(v3171, and(v2845, select(v926, v1980, true)));
                    float v3210 = select(v3208, v3170, v3204);
                    uint v3215 = asuint(((24.999998f * (v3210 * v3210)) * v3210));
                    uint v3216 = select((0.2f > v3210), v3215, select(v3208, asuint(v3170), asuint(v3204)));
                    v3219 = v3196;
                    v3220 = v3198;
                    v3221 = v3191;
                    v3222 = v3192;
                    v3223 = v3189;
                    v3224 = v3193;
                    v3225 = v3216;
                }
            }
            else
            {
                v3219 = v2851;
                v3220 = v2852;
                v3221 = v2853;
                v3222 = v2854;
                v3223 = v2855;
                v3224 = v2856;
                v3225 = v2857;
            }
            uint v3226 = v2850 + 1u;
            uint v3232 = v2849 + 1u;
            bool v3234 = and((!or((v3226 > 7u), (0.01f <= asfloat(v3225)))), (v3232 < 4096u));
            if (!v3234) break;
            v2849 = v3232;
            v2850 = v3226;
            v2851 = v3219;
            v2852 = v3220;
            v2853 = v3221;
            v2854 = v3222;
            v2855 = v3223;
            v2856 = v3224;
            v2857 = v3225;
        }
        uint v3236 = asuint(v2831);
        uint v3237 = asuint(v2832);
        uint v3238 = 1428u + v2828;
        uint v3239 = asuint(v2834);
        uint v3240 = asuint(v2836);
        uint v3241 = asuint(v2837);
        uint v3242 = asuint(v2838);
        uint v3243 = asuint(v2840);
        uint v3244 = asuint(v2842);
        uint v3245 = asuint(v2847);
        v3248 = v3243;
        v3249 = v3237;
        v3250 = v3244;
        v3251 = v3239;
        v3252 = v3236;
        v3253 = v3240;
        v3254 = v3241;
        v3255 = v3242;
        v3256 = v3238;
        v3257 = v3245;
        v3258 = v3219;
        v3259 = v3220;
        v3260 = v3221;
        v3261 = v3222;
        v3262 = v3223;
        v3263 = v3224;
        v3264 = v3225;
    }
    bool v3268 = and((0.01f < asfloat(v3264)), select(v926, v1980, true));
    uint v3269 = select(v3268, 0x3f800000u, 0u);
    float v3270 = select(v3268, 1.0f, 0.0f);
    uint v3273 = asuint((v3270 * asfloat(v3263)));
    uint v3276 = asuint((v3270 * asfloat(v3262)));
    uint v3279 = asuint((v3270 * asfloat(v3261)));
    uint v3282 = asuint((v3270 * asfloat(v3260)));
    uint v3285 = asuint((v3270 * asfloat(v3259)));
    uint v3288 = asuint((v3270 * asfloat(v3258)));
    result.v3305 = v3269;
    result.v3306 = v3279;
    result.v3307 = v3273;
    result.v3308 = v3276;
    result.v3309 = v3282;
    result.v3310 = v3248;
    result.v3311 = v3249;
    result.v3312 = v3250;
    result.v3313 = v3285;
    result.v3314 = v3251;
    result.v3315 = v3288;
    result.v3316 = v3252;
    result.v3317 = v3253;
    result.v3318 = v3254;
    result.v3319 = v3255;
    result.v3320 = v3256;
    result.v3321 = v3257;
    result.v3322 = v3258;
    result.v3323 = v3259;
    result.v3324 = v3260;
    result.v3325 = v3261;
    result.v3326 = v3262;
    return result;
}

struct RefineSecondaryHitResult
{
    uint v4297, v4298, v4299, v4300, v4301, v4302, v4303;
    uint v4304, v4305, v4306, v4307, v4308, v4309, v4310;
    uint v4311, v4312, v4313, v4314;
};

RefineSecondaryHitResult refineSecondaryHit(
    uint dataBias, uint2 gridSize, uint hitTag, bool v769, bool v926, float2 traceParams, uint v1929,
    bool v1980, float v1984, float v1986, float v1988, float v2010, float v2012, float v2017, bool v2398,
    float inv2266, float inv2270, uint v3495, uint v3496, uint v3497, uint v3498, uint v3562, float v3574,
    float v3582, float v3588, uint v3655, uint v3678, uint v3680, uint v3682)
{
    RefineSecondaryHitResult result;
    uint v3687 = uint(int(v3582));
    uint v3688 = uint(int(v3574));
    uint v3689 = gridSize.x + 0xffffffffu;
    uint v3690 = uint(int(v3588));
    uint v3694 = gridSize.y + 0xffffffffu;
    uint v3696 = uint(min(0, int(v3689)));
    uint v3697 = uint(max(0, int(v3689)));
    uint v3699 = uint(max(int(v3696), int(uint(min(int(v3697), int((v3680 + v3687)))))));
    uint v3701 = uint(max(int(v3696), int(uint(min(int(v3697), int((v3682 + v3688)))))));
    uint v3705 = uint(min(0, int(v3694)));
    uint v3706 = uint(max(0, int(v3694)));
    uint v3708 = uint(max(int(v3705), int(uint(min(int(v3706), int((v3678 + v3690)))))));
    uint v3709 = ((gridSize.x * gridSize.x) * gridSize.y) * v3562;
    uint v3712 = ((gridSize.y * v3701) + v3708) + ((gridSize.y * v3699) * gridSize.x);
    uint v3714 = min((v3712 + v3709), 0x07ffffffu);
    float4 v3715 = probeTable[v3714];
    uint v3717 = asuint(v3715.x);
    float4 v3718 = values15[v3714];
    uint v3720 = v3717 >> 29u;
    uint v3721 = (v3717 >> 29u) & 1u;
    bool v3726 = select(v926, v1980, true);
    uint v3728 = select(and((0.0f < v3718.x), v3726), 0x3f800000u, 0u);
    bool v3731 = and((0u == v3721), and((1.0f > v3718.x), v3726));
    float v3732 = select(v3731, 1.0f, 0.0f);
    bool v3734 = or((1u == v3721), or((0xffffffffu == v3717), v2398));

    float v3953;
    uint v3954, v3955, v3956, v3957, v3958, v3959;
    uint v3960, v3961, v3962, v3963, v3964;
    if (v3734)
    {
        v3953 = v3732;
        v3954 = v3720;
        v3955 = v3699;
        v3956 = v3701;
        v3957 = 0u;
        v3958 = 0u;
        v3959 = v3708;
        v3960 = v3655;
        v3961 = v3495;
        v3962 = v3496;
        v3963 = v3497;
        v3964 = v3498;
    }
    else
    {
        uint v3736 = v3562 << 4u;
        precise float v3746 = (0.5f + float(v3701)) * inv2266;
        precise float v3747 = (0.5f + float(v3699)) * inv2266;
        precise float v3750 = (0.5f + float(v3708)) * inv2270;
        uint v3752 = 0x7fffffc0u - dataBias;
        float4 v3755 = asfloat(probeData.Load4((min((1428u + v3736), v3752) + dataBias)));
        float v3763 = asfloat(probeData.Load((min((1520u + v3736), v3752) + dataBias)));
        float v3767 = mad(v3755.w, mad(v3746, 2.0f, -1.0f), v3755.y);
        float v3768 = mad(v3755.w, mad(v3747, 2.0f, -1.0f), v3755.x);
        float v3769 = 3.4641016f * v3755.w;
        float v3770 = v3767 - v2017;
        float v3772 = v3768 - v2010;
        precise float v3773 = v3769 * inv2266;
        float v3775 = select((v3769 == 0.0f), 0.0f, v3773);
        float v3777 = mad(v3763, mad(v3750, 2.0f, -1.0f), v3755.z) - v2012;
        float v3779 = mad(v3777, v3777, mad(v3772, v3772, (v3770 * v3770)));
        float v3780 = rsqrt(v3779);
        float v3781 = -v3780;
        precise float v3782 = v3770 * v3781;
        bool v3783 = v3770 == 0.0f;
        float v3784 = select(v3783, 0.0f, v3782);
        precise float v3786 = v3772 * v3781;
        bool v3787 = v3772 == 0.0f;
        float v3788 = select(v3787, 0.0f, v3786);
        precise float v3790 = v3777 * v3780;
        float v3792 = select((v3777 == 0.0f), 0.0f, v3790);
        precise float v3793 = v3780 * v3770;
        float v3795 = abs(v3788);
        float v3796 = abs(v3784);
        float v3798 = min(v3795, v3796);
        precise float v3805 = v3798 * rcp((5.421011e-20f + max(v3795, v3796)));
        float v3807 = select((v3798 == 0.0f), 0.0f, v3805);
        float v3813 = mad(mad(v3807, -0.025139097f, 0.041903883f), v3807, 0.08817707f);
        float v3815 = mad(mad(v3813, v3807, -0.24733374f), v3807, 0.0061572017f);
        float v3818 = mad(v3815, v3807, 0.63622653f);
        float v3819 = sqrt((1.0f - abs(v3792)));
        bool v3825 = and((v3795 < v3796), v3726);
        float v3829 = select(v3825, mad((-v3818), v3807, 0.99999595f), mad(v3818, v3807, 4.0675855e-06f));
        float v3830 = -v3829;
        float v3831 = mad(v3819, v3830, v3819);
        float v3842 = float((1u | (10u * ((v3717 >> 7u) & 1023u))));
        bool v3843 = and((-0.0f < v3792), v3726);
        uint v3844 = select(v3843, asuint(mad(v3830, v3819, 1.0f)), asuint(v3831));
        uint v3845 = select(v3843, asuint((1.0f - v3831)), asuint((v3829 * v3819)));
        float v3846 = 4.0f + float((1u | (10u * (127u & v3717))));
        float v3850 = asfloat((v3844 ^ (0x80000000u & asuint(v3788))));
        float v3852 = asfloat((v3845 ^ (0x80000000u & asuint(v3784))));
        float v3856 = traceParams.y * mad(4.0f, v3852, (4.0f + v3842));
        float4 v3857 = image17.GatherRed(filter1, float2((traceParams.x * mad(4.0f, v3850, v3846)), v3856));
        float v3863 = min(abs(v3857.w), v3775);
        float v3869 = min(abs(v3857.x), v3775);
        float v3870 = frac(mad(v3850, 4.0f, 3.5f));
        float v3872 = select((v3870 >= 1.0f), 0.99999994f, v3870);
        float v3873 = mad(v3852, 4.0f, 3.5f);
        float v3876 = mad((min(abs(v3857.z), v3775) - v3863), v3872, v3863);
        precise float v3877 = v3780 * v3772;
        float v3879 = mad((min(abs(v3857.y), v3775) - v3869), v3872, v3869);
        float v3881 = frac(v3873);
        float v3883 = select((v3881 >= 1.0f), 0.99999994f, v3881);
        float v3884 = mad(select(v3787, 0.0f, v3877), v1986, (select(v3783, 0.0f, v3793) * v1984));
        float v3886 = mad(v3792, v1988, v3884);
        bool v3888 = mad((v3879 - v3876), v3883, v3876) >= sqrt(v3779);
        float v3889 = max(0.0f, v3886);
        bool v3890 = and(v3888, v3726);
        uint v3894 = select(and((0u == (4u & v3720)), v3726), ((v3717 >> 17u) & 4095u), 8189u);
        float v3895 = select(v3890, 1.0f, 0.0f) * v3889;
        bool v3896 = 8191u == hitTag;
        bool v3897 = select(v3896, v2398, true);

        uint v3916;
        if (v3897)
        {
            v3916 = v3894;
        }
        else
        {
            bool v3899 = 0u != v3894;
            bool v3900 = 8189u != v3894;
            bool v3901 = select(v926, v769, true);
            float v3904 = asfloat(v1929);
            float v3907 = select(and(v3900, and(v3899, v3901)), (v3895 * v3904), asfloat(v3894));
            float v3912 = select(select(and(v3900, v3899), false, v3901), (v3895 * (1.0f - v3904)), v3907);
            uint v3913 = asuint(v3912);
            v3916 = v3913;
        }
        uint v3917 = asuint(v3779);
        uint v3918 = asuint(v3780);
        uint v3919 = asuint(v3872);
        uint v3920 = asuint(v3873);
        uint v3921 = asuint(v3883);
        uint v3922 = asuint(v3886);
        uint v3923 = asuint(v3889);
        uint v3924 = select(v3890, 0x3f800000u, 0u);
        bool v3928 = select(v3896, false, select(v926, v769, true));
        bool v3929 = select(v3896, false, v3726);
        uint v3931 = select(and((v3916 == hitTag), v3929), 0x3f800000u, 0u);
        float v3934 = asfloat(select(v3928, v3931, v3916));
        float v3936 = select(v3928, (v3895 * v3934), v3934);
        bool v3939 = and(v3928, and((8190u == hitTag), v3929));
        uint v3940 = select(v3939, asuint(v3895), asuint(v3936));
        float v3941 = select(v3939, v3895, v3936);
        uint v3946 = asuint(((24.999998f * (v3941 * v3941)) * v3941));
        uint v3948 = select(and((0.2f > v3941), v3726), v3946, v3940);
        float v3950 = asfloat(v3948) * v3732;
        v3953 = v3950;
        v3954 = v3940;
        v3955 = v3924;
        v3956 = v3923;
        v3957 = v3948;
        v3958 = v3728;
        v3959 = v3922;
        v3960 = v3921;
        v3961 = v3917;
        v3962 = v3918;
        v3963 = v3919;
        v3964 = v3920;
    }
    bool v3967 = select((0.01f > asfloat(v3957)), v2398, true);

    uint v4258;
    float v4259;
    uint v4260, v4261, v4262, v4263, v4264, v4265;
    uint v4266, v4267, v4268, v4269, v4270, v4271;
    if (v3967)
    {
        v4258 = v3728;
        v4259 = v3953;
        v4260 = v3562;
        v4261 = v3954;
        v4262 = v3955;
        v4263 = v3956;
        v4264 = v3957;
        v4265 = v3958;
        v4266 = v3959;
        v4267 = v3960;
        v4268 = v3961;
        v4269 = v3962;
        v4270 = v3963;
        v4271 = v3964;
    }
    else
    {
        uint v3969 = v3562 << 4u;
        bool v3970 = 8191u == hitTag;
        bool v3971 = 8190u == hitTag;
        float v3972 = asfloat(v1929);
        float v3973 = 1.0f - v3972;
        uint v3974 = 1428u + v3969;
        uint v3976 = 0u;
        uint v3977 = 0u;
        uint v3978 = v3728;
        float v3979 = v3953;
        uint v3980 = v3955;
        uint v3981 = v3956;
        uint v3982 = v3957;
        uint v3983 = v3958;
        uint v3984 = v3959;
        uint v3985 = v3960;
        uint v3986 = v3961;
        uint v3987 = v3962;
        uint v3988 = v3963;
        uint v3989 = v3964;

        uint v4233;
        float v4234;
        uint v4235, v4236, v4237, v4238, v4239, v4240;
        uint v4241, v4242, v4243, v4244;
        uint v4047 = 0x7fffffc0u - dataBias;
        float4 v4050 = asfloat(probeData.Load4((min(v3974, v4047) + dataBias)));
        float v4058 = asfloat(probeData.Load((min((v3969 + 1520u), v4047) + dataBias)));
        [loop] while (true)
        {
            uint v3990 = v3977 >> 2u;
            uint v3991 = (v3977 >> 1u) & 1u;
            uint v3992 = v3977 & 1u;
            bool v3997 = or((v3992 != v3678), or((v3991 != v3682), (v3990 != v3680)));
            if (v3997)
            {
                uint v4003 = uint(max(int(v3696), int(uint(min(int(v3697), int((v3990 + v3687)))))));
                uint v4005 = uint(max(int(v3696), int(uint(min(int(v3697), int((v3991 + v3688)))))));
                uint v4010 = uint(max(int(v3705), int(uint(min(int(v3706), int((v3992 + v3690)))))));
                uint v4013 = ((gridSize.y * v4005) + v4010) + ((gridSize.y * v4003) * gridSize.x);
                uint v4015 = min((v4013 + v3709), 0x07ffffffu);
                float4 v4016 = probeTable[v4015];
                uint v4018 = asuint(v4016.x);
                float4 v4019 = values15[v4015];
                uint v4021 = v4018 >> 29u;
                uint v4022 = (v4018 >> 29u) & 1u;
                uint v4027 = select((0.0f < v4019.x), 0x3f800000u, 0u);
                float v4030 = select(and((0u == v4022), (1.0f > v4019.x)), 1.0f, 0.0f);
                if (or((1u == v4022), (0xffffffffu == v4018)))
                {
                    v4233 = v4027;
                    v4234 = v4030;
                    v4235 = v4018;
                    v4236 = v4021;
                    v4237 = 0u;
                    v4238 = 0u;
                    v4239 = v4003;
                    v4240 = v4005;
                    v4241 = v4010;
                    v4242 = v3987;
                    v4243 = v3988;
                    v4244 = v3989;
                }
                else
                {
                    precise float v4043 = (0.5f + float(v4005)) * inv2266;
                    precise float v4044 = (0.5f + float(v4003)) * inv2266;
                    precise float v4046 = (0.5f + float(v4010)) * inv2270;
                    float v4066 = mad(v4050.w, mad(v4043, 2.0f, -1.0f), v4050.y);
                    float v4067 = mad(v4050.w, mad(v4044, 2.0f, -1.0f), v4050.x);
                    float v4069 = 3.4641016f * v4050.w;
                    float v4070 = v4066 - v2017;
                    float v4071 = v4067 - v2010;
                    float v4072 = mad(v4058, mad(v4046, 2.0f, -1.0f), v4050.z) - v2012;
                    precise float v4073 = v4069 * inv2266;
                    float v4075 = select((v4069 == 0.0f), 0.0f, v4073);
                    float v4078 = mad(v4072, v4072, mad(v4071, v4071, (v4070 * v4070)));
                    float v4079 = rsqrt(v4078);
                    float v4080 = -v4079;
                    precise float v4081 = v4070 * v4080;
                    bool v4082 = v4070 == 0.0f;
                    float v4083 = select(v4082, 0.0f, v4081);
                    precise float v4085 = v4071 * v4080;
                    bool v4086 = v4071 == 0.0f;
                    float v4087 = select(v4086, 0.0f, v4085);
                    precise float v4089 = v4072 * v4079;
                    float v4091 = select((v4072 == 0.0f), 0.0f, v4089);
                    precise float v4092 = v4079 * v4070;
                    float v4094 = abs(v4087);
                    float v4095 = abs(v4083);
                    float v4097 = min(v4094, v4095);
                    precise float v4101 = v4097 * rcp((5.421011e-20f + max(v4094, v4095)));
                    float v4103 = select((v4097 == 0.0f), 0.0f, v4101);
                    float v4108 = mad(mad(v4103, -0.025139097f, 0.041903883f), v4103, 0.08817707f);
                    float v4110 = mad(mad(v4108, v4103, -0.24733374f), v4103, 0.0061572017f);
                    float v4113 = mad(v4110, v4103, 0.63622653f);
                    float v4114 = sqrt((1.0f - abs(v4091)));
                    bool v4122 = -0.0f < v4091;
                    float v4123 = select((v4094 < v4095), mad((-v4113), v4103, 0.99999595f), mad(v4113, v4103, 4.0675855e-06f));
                    float v4124 = -v4123;
                    float v4125 = mad(v4114, v4124, v4114);
                    float v4136 = float((1u | (10u * ((v4018 >> 7u) & 1023u))));
                    uint v4137 = select(v4122, asuint(mad(v4124, v4114, 1.0f)), asuint(v4125));
                    uint v4138 = select(v4122, asuint((1.0f - v4125)), asuint((v4123 * v4114)));
                    float v4139 = 4.0f + float((1u | (10u * (127u & v4018))));
                    float v4143 = asfloat((v4137 ^ (0x80000000u & asuint(v4087))));
                    float v4145 = asfloat((v4138 ^ (0x80000000u & asuint(v4083))));
                    float v4149 = traceParams.y * mad(4.0f, v4145, (4.0f + v4136));
                    float4 v4150 = image17.GatherRed(filter1, float2((traceParams.x * mad(4.0f, v4143, v4139)), v4149));
                    float v4156 = min(abs(v4150.w), v4075);
                    float v4162 = min(abs(v4150.x), v4075);
                    float v4163 = frac(mad(v4143, 4.0f, 3.5f));
                    float v4165 = select((v4163 >= 1.0f), 0.99999994f, v4163);
                    float v4169 = mad((min(abs(v4150.z), v4075) - v4156), v4165, v4156);
                    precise float v4170 = v4079 * v4071;
                    float v4171 = select(v4086, 0.0f, v4170);
                    float v4172 = mad((min(abs(v4150.y), v4075) - v4162), v4165, v4162);
                    float v4174 = frac(mad(v4145, 4.0f, 3.5f));
                    float v4176 = select((v4174 >= 1.0f), 0.99999994f, v4174);
                    float v4177 = mad(v4171, v1986, (select(v4082, 0.0f, v4092) * v1984));
                    float v4179 = mad(v4091, v1988, v4177);
                    float v4180 = mad((v4172 - v4169), v4176, v4169);
                    uint v4185 = select((0u == (4u & v4021)), ((v4018 >> 17u) & 4095u), 8189u);
                    float v4186 = select((v4180 >= sqrt(v4078)), 1.0f, 0.0f) * max(0.0f, v4179);
                    bool v4187 = select(v3970, v2398, true);

                    uint v4204;
                    if (v4187)
                    {
                        v4204 = v4185;
                    }
                    else
                    {
                        bool v4189 = 0u != v4185;
                        bool v4190 = 8189u != v4185;
                        bool v4191 = select(v926, v769, true);
                        float v4196 = select(and(v4190, and(v4189, v4191)), (v4186 * v3972), asfloat(v4185));
                        float v4200 = select(select(and(v4190, v4189), false, v4191), (v4186 * v3973), v4196);
                        uint v4201 = asuint(v4200);
                        v4204 = v4201;
                    }
                    uint v4205 = asuint(v4078);
                    uint v4206 = asuint(v4079);
                    uint v4207 = asuint(v4171);
                    uint v4208 = asuint(v4176);
                    uint v4209 = asuint(v4179);
                    uint v4210 = asuint(v4180);
                    uint v4214 = select(v4187, select((v4204 == hitTag), 0x3f800000u, 0u), v4204);
                    float v4215 = asfloat(v4214);
                    float v4217 = select(v4187, (v4186 * v4215), v4215);
                    bool v4220 = and(v4187, and(v3971, v3726));
                    uint v4221 = select(v4220, asuint(v4186), asuint(v4217));
                    float v4222 = select(v4220, v4186, v4217);
                    uint v4227 = asuint(((24.999998f * (v4222 * v4222)) * v4222));
                    uint v4228 = select((0.2f > v4222), v4227, v4221);
                    float v4230 = asfloat(v4228) * v4030;
                    v4233 = v4027;
                    v4234 = v4230;
                    v4235 = v4227;
                    v4236 = v4221;
                    v4237 = v4228;
                    v4238 = v4027;
                    v4239 = v4207;
                    v4240 = v4210;
                    v4241 = v4209;
                    v4242 = v4208;
                    v4243 = v4205;
                    v4244 = v4206;
                }
            }
            else
            {
                v4233 = v3978;
                v4234 = v3979;
                v4235 = v3980;
                v4236 = v3981;
                v4237 = v3982;
                v4238 = v3983;
                v4239 = v3984;
                v4240 = v3985;
                v4241 = v3986;
                v4242 = v3987;
                v4243 = v3988;
                v4244 = v3989;
            }
            uint v4245 = v3977 + 1u;
            uint v4251 = v3976 + 1u;
            bool v4253 = and((!or((v4245 > 7u), (0.01f <= asfloat(v4237)))), (v4251 < 4096u));
            if (!v4253) break;
            v3976 = v4251;
            v3977 = v4245;
            v3978 = v4233;
            v3979 = v4234;
            v3980 = v4235;
            v3981 = v4236;
            v3982 = v4237;
            v3983 = v4238;
            v3984 = v4239;
            v3985 = v4240;
            v3986 = v4241;
            v3987 = v4242;
            v3988 = v4243;
            v3989 = v4244;
        }
        uint v4255 = asuint(v3973);
        v4258 = v4233;
        v4259 = v4234;
        v4260 = v3974;
        v4261 = v4255;
        v4262 = v4235;
        v4263 = v4236;
        v4264 = v4237;
        v4265 = v4238;
        v4266 = v4239;
        v4267 = v4240;
        v4268 = v4241;
        v4269 = v4242;
        v4270 = v4243;
        v4271 = v4244;
    }
    bool v4273 = and((0.01f < v4259), v3726);
    uint v4274 = select(v4273, 0x3f800000u, 0u);
    uint v4280 = asuint((select(v4273, 1.0f, 0.0f) * asfloat(v4265)));
    uint v4282 = select(and((0.01f < asfloat(v4264)), v3726), 0x3f800000u, 0u);
    result.v4297 = v3687;
    result.v4298 = v3688;
    result.v4299 = v3690;
    result.v4300 = v4274;
    result.v4301 = v4258;
    result.v4302 = v4282;
    result.v4303 = v4260;
    result.v4304 = v4280;
    result.v4305 = v4261;
    result.v4306 = v4262;
    result.v4307 = v4263;
    result.v4308 = v4264;
    result.v4309 = v4266;
    result.v4310 = v4267;
    result.v4311 = v4268;
    result.v4312 = v4269;
    result.v4313 = v4270;
    result.v4314 = v4271;
    return result;
}

struct TraceAdditionalLayersResult
{
    float v6365, v6366, v6367;
    uint v6368, v6369, v6370, v6371, v6372, v6373, v6374;
    uint v6375, v6376, v6377, v6378, v6379, v6380, v6381;
    uint v6382, v6383, v6384, v6385, v6386, v6387, v6388;
    uint v6389, v6390, v6391;
};

TraceAdditionalLayersResult traceAdditionalLayers(
    uint4 dispatchWords, uint dataBias, uint2 gridSize, float v424, float v426, float exposure, uint v529,
    uint hitTag, bool v769, float v798, float v800, float v802, float v804, bool v926, float2 traceParams,
    uint v1929, uint v1937, bool v1980, bool v1981, float v1984, float v1986, float v1988, float v2040,
    float v2044, float v2048, float4 v2133, float4 v2142, float v2266, float v2270, uint v2275,
    bool v2398, float inv2266, float inv2270, bool v3346, float v4332, float v4362, float v4364,
    float v4366)
{
    TraceAdditionalLayersResult result;
    float v4383 = mad(0.25f, (v424 - v1986), v802);
    float v4384 = mad(0.25f, (v426 - v1984), v804);
    float v4385 = mad(0.25f, (v798 - v1988), v800);
    float v4386 = v2133.w * v4383;
    uint v4388 = asuint(mad(v2133.w, v4383, v2142.x));
    float v4389 = v2133.w * v4384;
    uint v4391 = asuint(mad(v2133.w, v4384, v2142.y));
    float v4392 = v2142.w * v4385;
    uint v4394 = asuint(mad(v2142.w, v4385, v2142.z));
    uint v4396 = 0u;
    uint v4397 = 0u;
    uint v4398 = v4388;
    uint v4399 = v4391;
    uint v4400 = v4394;

    float v4401, v4404, v4407;
    [loop] while (true)
    {
        v4401 = asfloat(v4398);
        v4404 = asfloat(v4399);
        v4407 = asfloat(v4400);
        bool v4411 = and((abs(v4404) < 1.0f), (abs(v4401) < 1.0f));
        bool v4413 = or((v2275 <= v4397), and((abs(v4407) < 1.0f), v4411));
        uint v4415 = v4396 + 1u;
        if (!and((!v4413), (v4415 < 4096u))) break;
        uint v6331 = v4397 + 1u;
        uint v6332 = v6331 << 4u;
        float v6338 = asfloat(probeData.Load(1600u + v6332 + dataBias));
        float4 v6342 = asfloat(probeData.Load4(1668u + v6332 + dataBias));
        uint v6356 = asuint(mad(v6338, v4383, v6342.x));
        uint v6358 = asuint(mad(v6338, v4384, v6342.y));
        uint v6360 = asuint(mad(v6342.w, v4385, v6342.z));
        v4396 = v4415;
        v4397 = v6331;
        v4398 = v6356;
        v4399 = v6358;
        v4400 = v6360;
    }
    precise float v4420 = 0.0f - v1988;
    uint v4428 = select((0u != v529), 8190u, hitTag);
    uint v4429 = uint(float(v4397));
    float v4433 = max(asfloat((0x7fffffffu & v4398)), asfloat((0x7fffffffu & v4399)));
    float v4439 = max(0.0f, mad(v2266, mad(v4401, 0.5f, 0.5f), -0.5f));
    float v4440 = max(0.0f, mad(v2266, mad(v4404, 0.5f, 0.5f), -0.5f));
    float v4441 = max(0.0f, mad(v2270, mad(v4407, 0.5f, 0.5f), -0.5f));
    bool v4442 = select(v926, v1981, true);
    float v4444 = frac(v4439);
    float v4446 = select((v4444 >= 1.0f), 0.99999994f, v4444);
    float v4447 = frac(v4440);
    float v4449 = select((v4447 >= 1.0f), 0.99999994f, v4447);
    float v4450 = frac(v4441);
    float v4452 = select((v4450 >= 1.0f), 0.99999994f, v4450);
    bool v4455 = v2040 < v4452;
    bool v4456 = and((v2048 < v4446), v4442);
    uint v4457 = select(v4456, 1u, 0u);
    bool v4458 = and((v2044 < v4449), v4442);
    uint v4459 = select(v4458, 1u, 0u);
    bool v4460 = and(v4455, v4442);
    uint v4463 = select(v4460, 1u, 0u);
    float v4465 = select(v4458, 1.0f, 0.0f) - v4449;
    float v4467 = select(v4460, 1.0f, 0.0f) - v4452;
    float v4468 = (select(v4456, 1.0f, 0.0f) - v4446) * v1986;
    float v4469 = -v1984;
    float v4472 = mad(v4467, v4420, mad(v4465, v4469, (-v4468)));
    uint v4474 = 1u ^ v4457;
    uint v4476 = select(and((0.0f > v4472), v4442), v4474, v4457);
    float v4481 = mad(v4465, v4469, (-((float(v4476) - v4446) * v1986)));
    uint v4484 = 1u ^ v4459;
    bool v4485 = and((0.0f > mad(v4467, v4420, v4481)), v4442);
    uint v4486 = select(v4485, v4457, v4476);
    uint v4487 = select(v4485, v4484, v4459);
    float v4494 = mad((float(v4487) - v4449), v4469, (-((float(v4486) - v4446) * v1986)));
    bool v4496 = 0.0f > mad(v4467, v4420, v4494);
    bool v4497 = and(v4496, v4442);
    uint v4498 = select(v4497, v4457, v4486);
    uint v4499 = select(v4497, v4459, v4487);
    bool v4501 = select(v4496, select(v4455, false, v4442), v4460);
    float v4511 = mad((float(v4499) - v4449), v4469, (-((float(v4498) - v4446) * v1986)));
    float v4512 = mad((select(v4501, 1.0f, 0.0f) - v4452), v4420, v4511);
    bool v4514 = and((0.0f > v4512), v4442);
    uint v4515 = select(v4514, v4474, v4498);
    uint v4516 = select(v4514, v4484, v4499);
    uint v4517 = select(v4514, v4463, select(v4501, 1u, 0u));
    uint v4518 = 1u ^ v4463;
    float v4527 = mad((float(v4516) - v4449), v4469, (-((float(v4515) - v4446) * v1986)));
    bool v4529 = 0.0f > mad((float(v4517) - v4452), v4420, v4527);
    bool v4530 = and(v4529, v4442);
    uint v4531 = select(v4530, v4474, v4515);
    uint v4532 = select(v4530, v4459, v4516);
    uint v4533 = select(v4530, v4518, v4517);
    float v4542 = mad((float(v4532) - v4449), v4469, (-((float(int(v4531)) - v4446) * v1986)));
    float v4543 = mad((float(v4533) - v4452), v4420, v4542);
    float v4544 = select(and((v2275 == v4429), v4442), max(v4433, asfloat((0x7fffffffu & v4400))), 0.0f);
    bool v4546 = select((1.0f > v4544), v2398, true);

    float v5365, v5366, v5367;
    uint v5368;
    if (v4546)
    {
        v5365 = 0.0f;
        v5366 = 0.0f;
        v5367 = 0.0f;
        v5368 = v4533;
    }
    else
    {
        bool v4552 = and((0.0f > v4543), v4442);
        uint v4553 = select(v4552, v4457, v4531);
        uint v4554 = select(v4552, v4484, v4532);
        uint v4555 = select(v4552, v4518, v4533);
        uint v4556 = uint(int(floor(v4439)));
        uint v4557 = uint(int(floor(v4440)));
        uint v4559 = gridSize.x + 0xffffffffu;
        uint v4560 = uint(int(floor(v4441)));
        uint v4563 = gridSize.y + 0xffffffffu;
        uint v4564 = uint(min(0, int(v4559)));
        uint v4565 = uint(max(0, int(v4559)));
        uint v4567 = uint(max(int(v4564), int(uint(min(int(v4565), int((v4553 + v4556)))))));
        uint v4569 = uint(max(int(v4564), int(uint(min(int(v4565), int((v4554 + v4557)))))));
        uint v4574 = uint(min(0, int(v4563)));
        uint v4575 = uint(max(0, int(v4563)));
        uint v4577 = uint(max(int(v4574), int(uint(min(int(v4575), int((v4555 + v4560)))))));
        uint v4578 = ((gridSize.x * v4429) * gridSize.x) * gridSize.y;
        uint v4581 = ((gridSize.y * v4569) + v4577) + ((gridSize.y * v4567) * gridSize.x);
        float4 v4584 = values11[min((v4581 + v4578), 0x07ffffffu)];
        uint v4586 = asuint(v4584.x);
        uint v4587 = v4586 >> 29u;
        bool v4592 = or((1u == ((v4586 >> 29u) & 1u)), or((0xffffffffu == v4586), v2398));

        float v4944, v4945, v4946;
        uint v4947, v4948;
        if (v4592)
        {
            v4944 = 0.0f;
            v4945 = 0.0f;
            v4946 = 0.0f;
            v4947 = v4587;
            v4948 = 0u;
        }
        else
        {
            uint v4594 = 0x0001ffffu & v4586;
            uint v4595 = v4429 << 4u;
            precise float v4605 = (0.5f + float(v4569)) * inv2266;
            precise float v4606 = (0.5f + float(v4567)) * inv2266;
            float v4607 = -1.0233277f * v1988;
            precise float v4611 = (0.5f + float(v4577)) * inv2270;
            uint v4613 = 0x7fffffc0u - dataBias;
            float4 v4616 = asfloat(probeData.Load4((min((1508u + v4595), v4613) + dataBias)));
            float v4624 = asfloat(probeData.Load((min((1440u + v4595), v4613) + dataBias)));
            uint v4626 = v4594 * 56u;
            uint v4629 = (dispatchWords.y >> 20u) & 12u;
            uint2 v4631 = data4.Load2(((v4626 + 48u) + v4629));
            uint4 v4636 = data4.Load4(((v4626 + 32u) + v4629));
            float v4646 = mad(v4624, mad(v4605, 2.0f, -1.0f), v4616.y);
            float v4648 = mad(v4624, mad(v4606, 2.0f, -1.0f), v4616.x);
            float v4649 = v4646 - v4384;
            float v4650 = mad(v4616.w, mad(v4611, 2.0f, -1.0f), v4616.z);
            float v4651 = v4648 - v4383;
            float v4652 = v4646 - v804;
            float v4653 = v4648 - v802;
            float v4655 = v4650 - v4385;
            float v4656 = v4650 - v800;
            float v4658 = mad(v4655, v4655, mad(v4651, v4651, (v4649 * v4649)));
            float v4659 = rsqrt(v4658);
            float v4660 = sqrt(v4658);
            float v4661 = -v4659;
            precise float v4662 = v4649 * v4661;
            float v4664 = select((v4649 == 0.0f), 0.0f, v4662);
            precise float v4666 = v4651 * v4661;
            float v4668 = select((v4651 == 0.0f), 0.0f, v4666);
            precise float v4670 = v4655 * v4659;
            float v4672 = select((v4655 == 0.0f), 0.0f, v4670);
            float v4673 = abs(v4668);
            float v4674 = abs(v4664);
            float v4676 = min(v4673, v4674);
            float v4683 = sqrt((1.0f - abs(v4672)));
            precise float v4685 = v4676 * rcp((5.421011e-20f + max(v4673, v4674)));
            float v4687 = select((v4676 == 0.0f), 0.0f, v4685);
            float v4689 = mad(mad(v4687, -0.025139097f, 0.041903883f), v4687, 0.08817707f);
            float v4691 = mad(mad(v4689, v4687, -0.24733374f), v4687, 0.0061572017f);
            float v4692 = mad(v4691, v4687, 0.63622653f);
            uint4 v4694 = data4.Load4((v4626 + v4629));
            bool v4703 = select(v926, v1980, true);
            bool v4704 = and((v4673 < v4674), v4703);
            uint4 v4708 = data4.Load4(((v4626 + 16u) + v4629));
            float v4722 = select(v4704, mad((-v4692), v4687, 0.99999595f), mad(v4692, v4687, 4.0675855e-06f));
            float v4723 = -v4722;
            float v4724 = mad(v4683, v4723, v4683);
            bool v4735 = and((-0.0f < v4672), v4703);
            uint v4736 = select(v4735, asuint(mad(v4723, v4683, 1.0f)), asuint(v4724));
            uint v4737 = select(v4735, asuint((1.0f - v4724)), asuint((v4722 * v4683)));
            float v4739 = 4.0f + float((1u | (10u * (127u & v4586))));
            float v4740 = -1.0233277f * v1986;
            float v4744 = asfloat((v4736 ^ (0x80000000u & asuint(v4668))));
            float v4746 = asfloat((v4737 ^ (0x80000000u & asuint(v4664))));
            float v4747 = mad(4.0f, v4746, (4.0f + float((1u | (10u * (v4594 >> 7u))))));
            uint v4750 = select(and((0u == (4u & v4587)), v4703), ((v4586 >> 17u) & 4095u), 8189u);
            float v4752 = traceParams.y * v4747;
            float v4753 = -1.0233277f * v1984;
            float v4754 = frac(mad(v4744, 4.0f, 3.5f));
            float v4756 = select((v4754 >= 1.0f), 0.99999994f, v4754);
            float4 v4757 = image12.GatherRed(filter1, float2((traceParams.x * mad(4.0f, v4744, v4739)), v4752));
            float v4770 = mad(f16tof32(v4694.w), v4753, (f16tof32(v4694.y) * 0.88622755f));
            float v4773 = mad(f16tof32((v4694.y >> 16u)), v4740, (f16tof32(v4694.x) * 0.88622755f));
            float v4776 = mad(f16tof32((v4694.z >> 16u)), v4753, (f16tof32((v4694.x >> 16u)) * 0.88622755f));
            float v4782 = mad(f16tof32((v4694.w >> 16u)), v4740, v4776);
            float v4787 = (-0.8580852f * v1986) * v4420;
            float v4789 = mad(f16tof32(v4708.x), v4607, mad(f16tof32(v4694.z), v4753, v4773));
            float v4792 = mad(f16tof32((v4708.x >> 16u)), v4607, v4782);
            float v4795 = mad(f16tof32((v4708.y >> 16u)), v4740, mad(f16tof32(v4708.y), v4607, v4770));
            float v4798 = 0.4290426f * mad(v1986, v1986, (-(v1984 * v1984)));
            float v4803 = mad(f16tof32((v4708.z >> 16u)), v4787, v4792);
            float v4804 = (-0.8580852f * v1984) * v4420;
            float v4812 = mad(f16tof32((v4708.w >> 16u)), v4798, mad(f16tof32(v4708.z), v4787, v4789));
            float v4815 = mad(f16tof32((v4636.x >> 16u)), v4804, v4803);
            float v4816 = (0.8580852f * v1986) * v1984;
            float v4818 = mad(f16tof32(v4636.y), v4804, mad(f16tof32(v4708.w), v4787, v4795));
            float v4824 = mad(f16tof32((v4636.y >> 16u)), v4798, v4815);
            float v4825 = mad(v4656, v4656, mad(v4653, v4653, (v4652 * v4652)));
            float v4828 = 0.7853982f * mad((-0.946176f * v1988), v4420, -0.315392f);
            float v4830 = mad(f16tof32(v4636.z), v4816, mad(f16tof32(v4636.x), v4804, v4812));
            float v4833 = mad(f16tof32((v4636.z >> 16u)), v4816, v4824);
            float v4835 = rsqrt(max(v4825, 1.1754944e-38f));
            float v4838 = mad(f16tof32((v4636.w >> 16u)), v4798, mad(f16tof32(v4636.w), v4816, v4818));
            float v4851 = mad(f16tof32((v4631.x >> 16u)), v4828, v4833);
            float v4859 = max(0.0f, mad(f16tof32(v4631.x), v4828, v4830));
            float v4861 = max(0.0f, mad(f16tof32(v4631.y), v4828, v4838));
            float v4862 = select(and((abs(v4757.y) >= v4660), v4703), 1.0f, 0.0f);
            float v4863 = select(and((abs(v4757.x) >= v4660), v4703), 1.0f, 0.0f);
            float v4865 = select(and((abs(v4757.z) >= v4660), v4703), 1.0f, 0.0f);
            float v4866 = select(and((abs(v4757.w) >= v4660), v4703), 1.0f, 0.0f);
            float v4874 = mad((v4865 - v4866), v4756, v4866);
            precise float v4877 = log2((exposure * v4859)) * 0.5f;
            float v4879 = mad((-v1986), (v4835 * v4653), (v4469 * (v4835 * v4652)));
            float v4881 = frac(mad(v4746, 4.0f, 3.5f));
            float v4884 = mad(v4756, (v4862 - v4863), v4863) - v4874;
            precise float v4886 = log2((exposure * max(0.0f, v4851))) * 0.5f;
            float v4888 = mad(v4884, select((v4881 >= 1.0f), 0.99999994f, v4881), v4874);
            precise float v4890 = log2((exposure * v4861)) * 0.5f;
            float v4891 = max(0.0f, mad((v4835 * v4656), v4420, v4879));
            float v4893 = max(0.001f, v4888) * v4891;
            bool v4894 = 8191u == v4428;
            bool v4895 = select(v4894, v2398, true);

            uint v4914;
            if (v4895)
            {
                v4914 = v4750;
            }
            else
            {
                bool v4897 = 0u != v4750;
                bool v4898 = 8189u != v4750;
                bool v4899 = select(v926, v769, true);
                float v4902 = asfloat(v1929);
                float v4905 = select(and(v4898, and(v4897, v4899)), (v4893 * v4902), asfloat(v4750));
                float v4910 = select(select(and(v4898, v4897), false, v4899), (v4893 * (1.0f - v4902)), v4905);
                uint v4911 = asuint(v4910);
                v4914 = v4911;
            }
            float v4915 = exp2(v4877);
            float v4917 = exp2(v4890);
            float v4918 = exp2(v4886);
            bool v4921 = select(v4894, false, select(v926, v769, true));
            bool v4922 = select(v4894, false, v4703);
            uint v4924 = select(and((v4914 == v4428), v4922), 0x3f800000u, 0u);
            float v4927 = asfloat(select(v4921, v4924, v4914));
            float v4929 = select(v4921, (v4893 * v4927), v4927);
            bool v4932 = and(v4921, and((8190u == v4428), v4922));
            uint v4933 = select(v4932, asuint(v4893), asuint(v4929));
            float v4934 = select(v4932, v4893, v4929);
            uint v4939 = asuint(((24.999998f * (v4934 * v4934)) * v4934));
            uint v4941 = select(and((0.2f > v4934), v4703), v4939, v4933);
            v4944 = v4915;
            v4945 = v4918;
            v4946 = v4917;
            v4947 = v4933;
            v4948 = v4941;
        }
        bool v4951 = select((0.01f > asfloat(v4948)), v2398, true);

        float v5350, v5351, v5352;
        uint v5353, v5354;
        if (v4951)
        {
            v5350 = v4944;
            v5351 = v4945;
            v5352 = v4946;
            v5353 = v4947;
            v5354 = v4948;
        }
        else
        {
            uint v4957 = v4429 << 4u;
            float v4962 = (-0.8580852f * v1984) * v4420;
            float v4963 = -1.0233277f * v1984;
            float v4964 = -1.0233277f * v1988;
            float v4965 = -1.0233277f * v1986;
            float v4966 = (0.8580852f * v1986) * v1984;
            float v4967 = (-0.8580852f * v1986) * v4420;
            float v4968 = 0.7853982f * mad((-0.946176f * v1988), v4420, -0.315392f);
            float v4969 = 0.4290426f * mad(v1986, v1986, (-(v1984 * v1984)));
            uint v4970 = 1508u + v4957;
            bool v4971 = 8191u == v4428;
            bool v4972 = 8190u == v4428;
            float v4973 = asfloat(v1929);
            float v4974 = 1.0f - v4973;
            uint v4976 = 0u;
            uint v4977 = 0u;
            float v4978 = v4944;
            float v4979 = v4945;
            float v4980 = v4946;
            uint v4981 = v4948;

            float v5333, v5334, v5335;
            uint v5336;
            uint v5155 = 0x7fffffc0u - dataBias;
            float v5158 = asfloat(probeData.Load((min((v4957 + 1440u), v5155) + dataBias)));
            float4 v5162 = asfloat(probeData.Load4((min(v4970, v5155) + dataBias)));
            [loop] while (true)
            {
                uint v4982 = v4977 >> 2u;
                uint v4983 = (v4977 >> 1u) & 1u;
                uint v4984 = v4977 & 1u;
                bool v4989 = or((v4984 != v4555), or((v4983 != v4554), (v4982 != v4553)));
                if (v4989)
                {
                    uint v4995 = uint(max(int(v4564), int(uint(min(int(v4565), int((v4982 + v4556)))))));
                    uint v4997 = uint(max(int(v4564), int(uint(min(int(v4565), int((v4983 + v4557)))))));
                    uint v5002 = uint(max(int(v4574), int(uint(min(int(v4575), int((v4984 + v4560)))))));
                    uint v5005 = ((gridSize.y * v4997) + v5002) + ((gridSize.y * v4995) * gridSize.x);
                    float4 v5008 = values11[min((v5005 + v4578), 0x07ffffffu)];
                    uint v5010 = asuint(v5008.x);
                    bool v5014 = or((1u == ((v5010 >> 29u) & 1u)), (0xffffffffu == v5010));
                    if (v5014)
                    {
                        v5333 = 0.0f;
                        v5334 = 0.0f;
                        v5335 = 0.0f;
                        v5336 = 0u;
                    }
                    else
                    {
                        uint v5017 = 0x0001ffffu & v5010;
                        uint v5027 = select((0u == (4u & (v5010 >> 29u))), ((v5010 >> 17u) & 4095u), 8189u);
                        uint v5034 = v5017 * 56u;
                        uint v5036 = (dispatchWords.y >> 20u) & 12u;
                        uint4 v5038 = data4.Load4((v5034 + v5036));
                        uint4 v5045 = data4.Load4(((v5034 + 16u) + v5036));
                        uint4 v5052 = data4.Load4(((v5034 + 32u) + v5036));
                        uint2 v5059 = data4.Load2(((v5034 + 48u) + v5036));
                        float v5071 = mad(f16tof32((v5038.y >> 16u)), v4965, (f16tof32(v5038.x) * 0.88622755f));
                        float v5074 = mad(f16tof32((v5038.z >> 16u)), v4963, (f16tof32((v5038.x >> 16u)) * 0.88622755f));
                        float v5079 = mad(f16tof32((v5038.w >> 16u)), v4965, v5074);
                        float v5081 = mad(f16tof32(v5045.x), v4964, mad(f16tof32(v5038.z), v4963, v5071));
                        float v5084 = mad(f16tof32((v5045.x >> 16u)), v4964, v5079);
                        float v5089 = mad(f16tof32((v5045.z >> 16u)), v4967, v5084);
                        float v5097 = mad(f16tof32((v5045.w >> 16u)), v4969, mad(f16tof32(v5045.z), v4967, v5081));
                        float v5100 = mad(f16tof32((v5052.x >> 16u)), v4962, v5089);
                        float v5105 = mad(f16tof32((v5052.y >> 16u)), v4969, v5100);
                        float v5107 = mad(f16tof32(v5052.z), v4966, mad(f16tof32(v5052.x), v4962, v5097));
                        float v5110 = mad(f16tof32((v5052.z >> 16u)), v4966, v5105);
                        float v5115 = mad(f16tof32((v5059.x >> 16u)), v4968, v5110);
                        float v5117 = mad(f16tof32(v5038.w), v4963, (f16tof32(v5038.y) * 0.88622755f));
                        float v5118 = max(0.0f, mad(f16tof32(v5059.x), v4968, v5107));
                        float v5126 = mad(f16tof32((v5045.y >> 16u)), v4965, mad(f16tof32(v5045.y), v4964, v5117));
                        precise float v5128 = log2((exposure * v5118)) * 0.5f;
                        float v5132 = mad(f16tof32(v5052.y), v4962, mad(f16tof32(v5045.w), v4967, v5126));
                        float v5137 = mad(f16tof32((v5052.w >> 16u)), v4969, mad(f16tof32(v5052.w), v4966, v5132));
                        precise float v5141 = log2((exposure * max(0.0f, v5115))) * 0.5f;
                        float v5142 = max(0.0f, mad(f16tof32(v5059.y), v4968, v5137));
                        precise float v5145 = log2((exposure * v5142)) * 0.5f;
                        precise float v5147 = (0.5f + float(v4995)) * inv2266;
                        precise float v5148 = (0.5f + float(v4997)) * inv2266;
                        precise float v5152 = (0.5f + float(v5002)) * inv2270;
                        float v5167 = mad(v5158, mad(v5148, 2.0f, -1.0f), v5162.y);
                        float v5168 = mad(v5158, mad(v5147, 2.0f, -1.0f), v5162.x);
                        float v5169 = mad(v5162.w, mad(v5152, 2.0f, -1.0f), v5162.z);
                        float v5170 = v5167 - v4384;
                        float v5171 = v5168 - v4383;
                        float v5172 = v5169 - v4385;
                        float v5173 = v5167 - v804;
                        float v5174 = v5168 - v802;
                        float v5176 = v5169 - v800;
                        float v5178 = mad(v5172, v5172, mad(v5171, v5171, (v5170 * v5170)));
                        float v5179 = rsqrt(v5178);
                        float v5180 = sqrt(v5178);
                        float v5181 = -v5179;
                        precise float v5182 = v5171 * v5181;
                        float v5184 = select((v5171 == 0.0f), 0.0f, v5182);
                        precise float v5186 = v5170 * v5181;
                        float v5188 = select((v5170 == 0.0f), 0.0f, v5186);
                        precise float v5190 = v5172 * v5179;
                        float v5192 = select((v5172 == 0.0f), 0.0f, v5190);
                        float v5193 = abs(v5184);
                        float v5194 = abs(v5188);
                        float v5196 = min(v5193, v5194);
                        float v5200 = sqrt((1.0f - abs(v5192)));
                        precise float v5202 = v5196 * rcp((5.421011e-20f + max(v5193, v5194)));
                        float v5204 = select((v5196 == 0.0f), 0.0f, v5202);
                        float v5209 = mad(mad(v5204, -0.025139097f, 0.041903883f), v5204, 0.08817707f);
                        float v5211 = mad(mad(v5209, v5204, -0.24733374f), v5204, 0.0061572017f);
                        float v5212 = mad(v5211, v5204, 0.63622653f);
                        bool v5216 = -0.0f < v5192;
                        float v5217 = select((v5193 < v5194), mad((-v5212), v5204, 0.99999595f), mad(v5212, v5204, 4.0675855e-06f));
                        float v5220 = -v5217;
                        float v5221 = mad(v5200, v5220, v5200);
                        uint v5228 = select(v5216, asuint(mad(v5220, v5200, 1.0f)), asuint(v5221));
                        uint v5230 = select(v5216, asuint((1.0f - v5221)), asuint((v5217 * v5200)));
                        float v5232 = mad(v5176, v5176, mad(v5174, v5174, (v5173 * v5173)));
                        float v5237 = rsqrt(max(v5232, 1.1754944e-38f));
                        float v5244 = 4.0f + float((1u | (10u * (127u & v5010))));
                        float v5248 = asfloat((v5228 ^ (0x80000000u & asuint(v5184))));
                        float v5251 = asfloat((v5230 ^ (0x80000000u & asuint(v5188))));
                        float v5252 = mad(4.0f, v5251, (4.0f + float((1u | (10u * (v5017 >> 7u))))));
                        float v5254 = mad((-v1986), (v5237 * v5174), (v4469 * (v5237 * v5173)));
                        float v5257 = frac(mad(v5248, 4.0f, 3.5f));
                        float v5259 = select((v5257 >= 1.0f), 0.99999994f, v5257);
                        float v5261 = frac(mad(v5251, 4.0f, 3.5f));
                        float v5264 = max(0.0f, mad((v5237 * v5176), v4420, v5254));
                        float v5265 = traceParams.y * v5252;
                        float4 v5266 = image12.GatherRed(filter1, float2((traceParams.x * mad(4.0f, v5248, v5244)), v5265));
                        float v5278 = select((abs(v5266.x) >= v5180), 1.0f, 0.0f);
                        float v5279 = select((abs(v5266.y) >= v5180), 1.0f, 0.0f) - v5278;
                        float v5284 = select((abs(v5266.w) >= v5180), 1.0f, 0.0f);
                        float v5285 = select((abs(v5266.z) >= v5180), 1.0f, 0.0f) - v5284;
                        float v5286 = mad(v5285, v5259, v5284);
                        float v5288 = mad((mad(v5259, v5279, v5278) - v5286), select((v5261 >= 1.0f), 0.99999994f, v5261), v5286);
                        float v5290 = max(0.001f, v5288) * v5264;
                        bool v5291 = select(v4971, v2398, true);

                        uint v5308;
                        if (v5291)
                        {
                            v5308 = v5027;
                        }
                        else
                        {
                            bool v5293 = 0u != v5027;
                            bool v5294 = 8189u != v5027;
                            bool v5295 = select(v926, v769, true);
                            float v5300 = select(and(v5294, and(v5293, v5295)), (v5290 * v4973), asfloat(v5027));
                            float v5304 = select(select(and(v5294, v5293), false, v5295), (v5290 * v4974), v5300);
                            uint v5305 = asuint(v5304);
                            v5308 = v5305;
                        }
                        float v5309 = exp2(v5128);
                        float v5310 = exp2(v5141);
                        float v5311 = exp2(v5145);
                        uint v5315 = select(v5291, select((v5308 == v4428), 0x3f800000u, 0u), v5308);
                        float v5316 = asfloat(v5315);
                        float v5318 = select(v5291, (v5290 * v5316), v5316);
                        bool v5322 = and(v5291, and(v4972, select(v926, v1980, true)));
                        float v5324 = select(v5322, v5290, v5318);
                        uint v5329 = asuint(((24.999998f * (v5324 * v5324)) * v5324));
                        uint v5330 = select((0.2f > v5324), v5329, select(v5322, asuint(v5290), asuint(v5318)));
                        v5333 = v5309;
                        v5334 = v5310;
                        v5335 = v5311;
                        v5336 = v5330;
                    }
                }
                else
                {
                    v5333 = v4978;
                    v5334 = v4979;
                    v5335 = v4980;
                    v5336 = v4981;
                }
                uint v5337 = v4977 + 1u;
                uint v5343 = v4976 + 1u;
                bool v5345 = and((!or((v5337 > 7u), (0.01f <= asfloat(v5336)))), (v5343 < 4096u));
                if (!v5345) break;
                v4976 = v5343;
                v4977 = v5337;
                v4978 = v5333;
                v4979 = v5334;
                v4980 = v5335;
                v4981 = v5336;
            }
            uint v5347 = asuint(v4964);
            v5350 = v5333;
            v5351 = v5334;
            v5352 = v5335;
            v5353 = v5347;
            v5354 = v5336;
        }
        bool v5358 = and((0.01f < asfloat(v5354)), select(v926, v1980, true));
        float v5359 = select(v5358, 1.0f, 0.0f);
        precise float v5360 = v5359 * v5350;
        precise float v5361 = v5359 * v5351;
        precise float v5362 = v5359 * v5352;
        v5365 = v5362;
        v5366 = v5361;
        v5367 = v5360;
        v5368 = v5353;
    }
    float v5370 = v5367 * v5367;
    float v5371 = v5366 * v5366;
    float v5372 = v5365 * v5365;
    float v5374 = saturate((19.999996f * (-0.95f + v4544)));
    bool v5379 = or((!(0.0f < v5374)), or(v926, or(v3346, v769)));

    float v5492, v5493, v5494;
    uint v5495;
    if (or((0u != v4428), v5379))
    {
        v5492 = v5370;
        v5493 = v5371;
        v5494 = v5372;
        v5495 = v5368;
    }
    else
    {
        float v5382 = -1.0233277f * v1986;
        float v5383 = -1.0233277f * v1984;
        float v5384 = -1.0233277f * v1988;
        float3 v5391 = asfloat(probeData.Load3((1996u + dataBias)));
        float v5395 = mad(v5391.z, v802, v5391.x);
        float v5396 = mad(v5391.z, v804, v5391.y);
        float4 v5397 = layers13.SampleLevel(filter2, float3(v5395, v5396, 0.0f), 0.0f);
        float4 v5402 = layers13.SampleLevel(filter2, float3(v5395, v5396, 1.0f), 0.0f);
        float4 v5407 = layers13.SampleLevel(filter2, float3(v5395, v5396, 2.0f), 0.0f);
        uint v5410 = asuint(v5407.y);
        float4 v5413 = layers13.SampleLevel(filter2, float3(v5395, v5396, 3.0f), 0.0f);
        float4 v5418 = layers13.SampleLevel(filter2, float3(v5395, v5396, 4.0f), 0.0f);
        float4 v5423 = layers13.SampleLevel(filter2, float3(v5395, v5396, 5.0f), 0.0f);
        float4 v5428 = layers13.SampleLevel(filter2, float3(v5395, v5396, 6.0f), 0.0f);
        float v5440 = mad(v5402.x, v5383, mad(0.88622755f, v5397.x, (v5397.w * v5382)));
        float v5441 = mad(v5407.z, v5384, mad(v5402.z, v5383, (0.88622755f * v5397.z)));
        float v5442 = mad(v5402.w, v5382, mad(v5402.y, v5383, (0.88622755f * v5397.y)));
        float v5445 = (-0.8580852f * v1986) * v4420;
        float v5451 = (-0.8580852f * v1984) * v4420;
        float v5452 = 0.4290426f * mad(v1986, v1986, (-(v1984 * v1984)));
        float v5453 = mad(v5413.y, v5445, mad(v5407.y, v5384, v5442));
        float v5454 = mad(v5413.z, v5445, mad(v5407.w, v5382, v5441));
        float v5455 = mad(v5413.x, v5445, mad(v5407.x, v5384, v5440));
        float v5456 = (0.8580852f * v1986) * v1984;
        float v5462 = mad(v5418.w, v5452, mad(v5418.y, v5451, v5453));
        float v5463 = mad(v5423.z, v5456, mad(v5418.z, v5451, v5454));
        float v5464 = mad(v5418.x, v5451, mad(v5413.w, v5452, v5455));
        float v5465 = 0.7853982f * mad((-0.946176f * v1988), v4420, -0.315392f);
        float v5471 = mad(v5428.y, v5465, mad(v5423.y, v5456, v5462));
        float v5472 = mad(v5428.z, v5465, mad(v5423.w, v5452, v5463));
        float v5473 = mad(v5428.x, v5465, mad(v5423.x, v5456, v5464));
        float v5474 = v4332 * (1.0f - asfloat(v1929));
        float v5482 = mad(v5474, max(0.0f, (exposure * v5471)), (-v5371));
        float v5484 = mad(v5474, max(0.0f, (exposure * v5473)), (-v5370));
        float v5486 = mad(v5474, max(0.0f, (exposure * v5472)), (-v5372));
        float v5487 = mad(v5482, v5374, v5371);
        float v5488 = mad(v5484, v5374, v5370);
        float v5489 = mad(v5486, v5374, v5372);
        v5492 = v5488;
        v5493 = v5487;
        v5494 = v5489;
        v5495 = v5410;
    }
    float v5497 = 0.07599088f * asfloat(v1937);
    uint v5499 = asuint((v2133.x + v4386));
    uint v5501 = asuint((v2133.y + v4389));
    uint v5503 = asuint((v2133.z + v4392));
    float v5504 = v5497 * v5494;
    float v5505 = mad(v5497, v5493, v4364);
    uint v5507 = 0u;
    uint v5508 = 0u;
    uint v5509 = v5503;
    uint v5510 = v5501;
    uint v5511 = v5499;

    float v5512, v5515, v5518;
    [loop] while (true)
    {
        v5512 = asfloat(v5511);
        v5515 = asfloat(v5510);
        v5518 = asfloat(v5509);
        bool v5522 = and((abs(v5515) < 1.0f), (abs(v5512) < 1.0f));
        bool v5524 = or((v2275 <= v5508), and((abs(v5518) < 1.0f), v5522));
        uint v5526 = v5507 + 1u;
        if (!and((!v5524), (v5526 < 4096u))) break;
        uint v6300 = v5508 + 1u;
        uint v6301 = v6300 << 4u;
        float4 v6307 = asfloat(probeData.Load4(1588u + v6301 + dataBias));
        float v6322 = asfloat(probeData.Load(1680u + v6301 + dataBias));
        uint v6325 = asuint(mad(v6307.w, v4383, v6307.x));
        uint v6327 = asuint(mad(v6307.w, v4384, v6307.y));
        uint v6329 = asuint(mad(v6322, v4385, v6307.z));
        v5507 = v5526;
        v5508 = v6300;
        v5509 = v6329;
        v5510 = v6327;
        v5511 = v6325;
    }
    float v5534 = mad(v5497, v5492, v4362);
    float v5536 = v5504 + v4366;
    uint v5542 = uint(float(v5508));
    float v5546 = max(asfloat((0x7fffffffu & v5511)), asfloat((0x7fffffffu & v5510)));
    float v5547 = max(v5546, asfloat((0x7fffffffu & v5509)));
    float v5548 = max(0.0f, mad(v2266, mad(v5515, 0.5f, 0.5f), -0.5f));
    float v5549 = max(0.0f, mad(v2270, mad(v5518, 0.5f, 0.5f), -0.5f));
    float v5550 = max(0.0f, mad(v2266, mad(v5512, 0.5f, 0.5f), -0.5f));
    float v5552 = floor(v5548);
    float v5553 = frac(v5548);
    float v5555 = select((v5553 >= 1.0f), 0.99999994f, v5553);
    float v5556 = floor(v5550);
    float v5557 = frac(v5550);
    float v5559 = select((v5557 >= 1.0f), 0.99999994f, v5557);
    float v5560 = frac(v5549);
    float v5562 = select((v5560 >= 1.0f), 0.99999994f, v5560);
    bool v5564 = select(v926, v1980, true);
    bool v5565 = and((v2275 == v5542), v5564);
    bool v5567 = v2040 < v5562;
    bool v5568 = and((v2044 < v5555), v5564);
    uint v5569 = select(v5568, 1u, 0u);
    bool v5570 = and((v2048 < v5559), v5564);
    uint v5571 = select(v5570, 1u, 0u);
    bool v5572 = and(v5567, v5564);
    uint v5575 = select(v5572, 1u, 0u);
    float v5579 = select(v5572, 1.0f, 0.0f) - v5562;
    float v5580 = v4469 * (select(v5568, 1.0f, 0.0f) - v5555);
    float v5581 = -v1986;
    float v5582 = mad((select(v5570, 1.0f, 0.0f) - v5559), v5581, v5580);
    uint v5585 = 1u ^ v5571;
    bool v5586 = and((0.0f > mad(v5579, v4420, v5582)), v5564);
    uint v5587 = select(v5586, v5585, v5571);
    float v5591 = mad(v5579, v4420, mad(v5581, (float(v5587) - v5559), v5580));
    uint v5593 = 1u ^ v5569;
    bool v5594 = and((0.0f > v5591), v5564);
    uint v5595 = select(v5594, v5571, v5587);
    uint v5596 = select(v5594, v5593, v5569);
    float v5602 = mad(v5581, (float(v5595) - v5559), (v4469 * (float(v5596) - v5555)));
    bool v5604 = 0.0f > mad(v5579, v4420, v5602);
    bool v5605 = and(v5604, v5564);
    uint v5606 = select(v5605, v5571, v5595);
    uint v5607 = select(v5605, v5569, v5596);
    bool v5609 = select(v5604, select(v5567, false, v5564), v5572);
    float v5618 = mad(v5581, (float(v5606) - v5559), (v4469 * (float(v5607) - v5555)));
    float v5619 = mad((select(v5609, 1.0f, 0.0f) - v5562), v4420, v5618);
    bool v5621 = and((0.0f > v5619), v5564);
    uint v5622 = select(v5621, v5593, v5607);
    uint v5623 = select(v5621, v5585, v5606);
    uint v5624 = select(v5621, v5575, select(v5609, 1u, 0u));
    uint v5625 = 1u ^ v5575;
    float v5631 = float(v5624) - v5562;
    uint v5632 = asuint(v5631);
    float v5634 = mad(v5581, (float(v5623) - v5559), (v4469 * (float(v5622) - v5555)));
    float v5635 = mad(v5631, v4420, v5634);
    bool v5637 = and((0.0f > v5635), v5564);
    uint v5638 = select(v5637, v5569, v5622);
    uint v5639 = select(v5637, v5585, v5623);
    uint v5640 = select(v5637, v5625, v5624);
    float v5641 = float(v5638);
    float v5642 = float(int(v5639));
    float v5643 = float(v5640);
    float v5648 = mad(v5581, (v5642 - v5559), (v4469 * (v5641 - v5555)));
    bool v5651 = and((0.0f > mad((v5643 - v5562), v4420, v5648)), v5564);
    uint v5652 = select(v5651, v5571, v5639);
    uint v5653 = select(v5651, v5593, v5638);
    uint v5654 = select(v5651, v5625, v5640);
    float v5655 = select(v5565, v5547, 0.0f);
    bool v5657 = select((1.0f > v5655), v2398, true);

    uint v6255, v6256, v6257, v6258, v6259, v6260;
    uint v6261, v6262, v6263, v6264, v6265, v6266;
    uint v6267, v6268;
    if (v5657)
    {
        uint v6248 = asuint(v5552);
        uint v6249 = asuint(v5556);
        uint v6250 = asuint(v5635);
        uint v6251 = asuint(v5641);
        uint v6252 = asuint(v5642);
        uint v6253 = asuint(v5643);
        v6255 = v6249;
        v6256 = v6248;
        v6257 = 0u;
        v6258 = 0u;
        v6259 = 0u;
        v6260 = v5542;
        v6261 = 0u;
        v6262 = v5593;
        v6263 = v6252;
        v6264 = v6251;
        v6265 = v6253;
        v6266 = v6250;
        v6267 = v5632;
        v6268 = v5495;
    }
    else
    {
        uint v5660 = uint(int(v5556));
        uint v5661 = uint(int(v5552));
        uint v5662 = gridSize.x + 0xffffffffu;
        uint v5663 = uint(int(floor(v5549)));
        uint v5667 = gridSize.y + 0xffffffffu;
        uint v5669 = uint(min(0, int(v5662)));
        uint v5670 = uint(max(0, int(v5662)));
        uint v5672 = uint(max(int(v5669), int(uint(min(int(v5670), int((v5652 + v5660)))))));
        uint v5674 = uint(max(int(v5669), int(uint(min(int(v5670), int((v5653 + v5661)))))));
        uint v5678 = uint(min(0, int(v5667)));
        uint v5679 = uint(max(0, int(v5667)));
        uint v5681 = uint(max(int(v5678), int(uint(min(int(v5679), int((v5654 + v5663)))))));
        uint v5682 = ((gridSize.x * gridSize.x) * gridSize.y) * v5542;
        uint v5685 = ((gridSize.y * v5674) + v5681) + ((gridSize.y * v5672) * gridSize.x);
        uint v5687 = min((v5685 + v5682), 0x07ffffffu);
        float4 v5688 = probeTable[v5687];
        uint v5690 = asuint(v5688.x);
        float4 v5691 = values15[v5687];
        uint v5693 = v5690 >> 29u;
        uint v5694 = (v5690 >> 29u) & 1u;
        uint v5700 = select(and((0.0f < v5691.x), v5564), 0x3f800000u, 0u);
        bool v5703 = and((0u == v5694), and((1.0f > v5691.x), v5564));
        float v5704 = select(v5703, 1.0f, 0.0f);
        bool v5706 = or((1u == v5694), or((0xffffffffu == v5690), v2398));

        float v5930;
        uint v5931, v5932, v5933, v5934, v5935, v5936;
        uint v5937;
        if (v5706)
        {
            v5930 = v5704;
            v5931 = v5693;
            v5932 = v5674;
            v5933 = 0u;
            v5934 = 0u;
            v5935 = v5681;
            v5936 = v5632;
            v5937 = v5495;
        }
        else
        {
            uint v5708 = v5542 << 4u;
            precise float v5718 = (0.5f + float(v5674)) * inv2266;
            precise float v5719 = (0.5f + float(v5672)) * inv2266;
            uint v5724 = 0x7fffffc0u - dataBias;
            float4 v5727 = asfloat(probeData.Load4((min((1428u + v5708), v5724) + dataBias)));
            float v5735 = asfloat(probeData.Load((min((1520u + v5708), v5724) + dataBias)));
            precise float v5737 = (0.5f + float(v5681)) * inv2270;
            float v5742 = mad(v5727.w, mad(v5718, 2.0f, -1.0f), v5727.y);
            float v5744 = mad(v5727.w, mad(v5719, 2.0f, -1.0f), v5727.x);
            float v5745 = v5742 - v4384;
            float v5746 = mad(v5735, mad(v5737, 2.0f, -1.0f), v5727.z);
            float v5747 = v5744 - v4383;
            float v5748 = v5742 - v804;
            float v5749 = v5744 - v802;
            float v5751 = v5746 - v4385;
            float v5752 = v5746 - v800;
            float v5754 = mad(v5751, v5751, mad(v5747, v5747, (v5745 * v5745)));
            float v5755 = rsqrt(v5754);
            float v5756 = sqrt(v5754);
            float v5757 = -v5755;
            precise float v5758 = v5745 * v5757;
            float v5760 = select((v5745 == 0.0f), 0.0f, v5758);
            precise float v5762 = v5747 * v5757;
            float v5764 = select((v5747 == 0.0f), 0.0f, v5762);
            precise float v5766 = v5751 * v5755;
            float v5768 = select((v5751 == 0.0f), 0.0f, v5766);
            float v5769 = abs(v5764);
            float v5770 = abs(v5760);
            float v5772 = min(v5769, v5770);
            precise float v5778 = v5772 * rcp((5.421011e-20f + max(v5769, v5770)));
            float v5780 = select((v5772 == 0.0f), 0.0f, v5778);
            float v5782 = mad(mad(v5780, -0.025139097f, 0.041903883f), v5780, 0.08817707f);
            float v5784 = mad(mad(v5782, v5780, -0.24733374f), v5780, 0.0061572017f);
            float v5787 = mad(v5784, v5780, 0.63622653f);
            float v5788 = sqrt((1.0f - abs(v5768)));
            bool v5794 = and((v5769 < v5770), v5564);
            float v5798 = select(v5794, mad((-v5787), v5780, 0.99999595f), mad(v5787, v5780, 4.0675855e-06f));
            float v5799 = -v5798;
            float v5800 = mad(v5788, v5799, v5788);
            float v5811 = float((1u | (10u * ((v5690 >> 7u) & 1023u))));
            bool v5812 = and((-0.0f < v5768), v5564);
            uint v5813 = select(v5812, asuint(mad(v5799, v5788, 1.0f)), asuint(v5800));
            uint v5814 = select(v5812, asuint((1.0f - v5800)), asuint((v5798 * v5788)));
            float v5815 = 4.0f + float((1u | (10u * (127u & v5690))));
            uint v5821 = select(and((0u == (4u & v5693)), v5564), ((v5690 >> 17u) & 4095u), 8189u);
            float v5822 = asfloat((v5813 ^ (0x80000000u & asuint(v5764))));
            float v5824 = asfloat((v5814 ^ (0x80000000u & asuint(v5760))));
            float v5827 = traceParams.y * mad(4.0f, v5824, (4.0f + v5811));
            float4 v5830 = image17.GatherRed(filter1, float2((traceParams.x * mad(4.0f, v5822, v5815)), v5827));
            float v5836 = mad(v5752, v5752, mad(v5749, v5749, (v5748 * v5748)));
            float v5838 = rsqrt(max(v5836, 1.1754944e-38f));
            float v5840 = v5838 * v5749;
            float v5856 = frac(mad(v5822, 4.0f, 3.5f));
            float v5858 = select((v5856 >= 1.0f), 0.99999994f, v5856);
            float v5859 = select(and((abs(v5830.y) >= v5756), v5564), 1.0f, 0.0f);
            float v5860 = select(and((abs(v5830.x) >= v5756), v5564), 1.0f, 0.0f);
            float v5862 = select(and((abs(v5830.z) >= v5756), v5564), 1.0f, 0.0f);
            float v5863 = select(and((abs(v5830.w) >= v5756), v5564), 1.0f, 0.0f);
            float v5866 = mad((v5862 - v5863), v5858, v5863);
            float v5868 = frac(mad(v5824, 4.0f, 3.5f));
            float v5871 = mad(v5858, (v5859 - v5860), v5860) - v5866;
            float v5872 = mad((v5838 * v5752), v4420, mad(v5581, v5840, (v4469 * (v5838 * v5748))));
            float v5873 = mad(v5871, select((v5868 >= 1.0f), 0.99999994f, v5868), v5866);
            float v5875 = max(0.001f, v5873);
            float v5876 = v5875 * max(0.0f, v5872);
            bool v5877 = 8191u == v4428;
            bool v5878 = select(v5877, v2398, true);

            uint v5897;
            if (v5878)
            {
                v5897 = v5821;
            }
            else
            {
                bool v5880 = 0u != v5821;
                bool v5881 = 8189u != v5821;
                bool v5882 = select(v926, v769, true);
                float v5885 = asfloat(v1929);
                float v5888 = select(and(v5881, and(v5880, v5882)), (v5876 * v5885), asfloat(v5821));
                float v5893 = select(select(and(v5881, v5880), false, v5882), (v5876 * (1.0f - v5885)), v5888);
                uint v5894 = asuint(v5893);
                v5897 = v5894;
            }
            uint v5898 = asuint(v5752);
            uint v5899 = asuint(v5840);
            uint v5900 = asuint(v5872);
            uint v5901 = asuint(v5875);
            bool v5905 = select(v5877, false, select(v926, v769, true));
            bool v5906 = select(v5877, false, v5564);
            uint v5908 = select(and((v5897 == v4428), v5906), 0x3f800000u, 0u);
            float v5911 = asfloat(select(v5905, v5908, v5897));
            float v5913 = select(v5905, (v5876 * v5911), v5911);
            bool v5916 = and(v5905, and((8190u == v4428), v5906));
            uint v5917 = select(v5916, asuint(v5876), asuint(v5913));
            float v5918 = select(v5916, v5876, v5913);
            uint v5923 = asuint(((24.999998f * (v5918 * v5918)) * v5918));
            uint v5925 = select(and((0.2f > v5918), v5564), v5923, v5917);
            float v5927 = asfloat(v5925) * v5704;
            v5930 = v5927;
            v5931 = v5917;
            v5932 = v5901;
            v5933 = v5925;
            v5934 = v5700;
            v5935 = v5900;
            v5936 = v5899;
            v5937 = v5898;
        }
        bool v5940 = select((0.01f > asfloat(v5933)), v2398, true);

        uint v6226;
        float v6227;
        uint v6228, v6229, v6230, v6231, v6232, v6233;
        uint v6234, v6235;
        if (v5940)
        {
            v6226 = v5700;
            v6227 = v5930;
            v6228 = v5542;
            v6229 = v5931;
            v6230 = v5932;
            v6231 = v5933;
            v6232 = v5934;
            v6233 = v5935;
            v6234 = v5936;
            v6235 = v5937;
        }
        else
        {
            uint v5942 = v5542 << 4u;
            bool v5943 = 8191u == v4428;
            bool v5944 = 8190u == v4428;
            float v5945 = asfloat(v1929);
            float v5946 = 1.0f - v5945;
            uint v5947 = 1428u + v5942;
            uint v5949 = 0u;
            uint v5950 = 0u;
            uint v5951 = v5700;
            float v5952 = v5930;
            uint v5953 = v5932;
            uint v5954 = v5933;
            uint v5955 = v5934;
            uint v5956 = v5935;
            uint v5957 = v5936;
            uint v5958 = v5937;

            uint v6205;
            float v6206;
            uint v6207, v6208, v6209, v6210, v6211, v6212;
            uint v6016 = 0x7fffffc0u - dataBias;
            float4 v6019 = asfloat(probeData.Load4((min(v5947, v6016) + dataBias)));
            float v6027 = asfloat(probeData.Load((min((v5942 + 1520u), v6016) + dataBias)));
            [loop] while (true)
            {
                uint v5959 = v5950 >> 2u;
                uint v5960 = (v5950 >> 1u) & 1u;
                uint v5961 = v5950 & 1u;
                bool v5966 = or((v5961 != v5654), or((v5960 != v5653), (v5959 != v5652)));
                if (v5966)
                {
                    uint v5972 = uint(max(int(v5669), int(uint(min(int(v5670), int((v5959 + v5660)))))));
                    uint v5974 = uint(max(int(v5669), int(uint(min(int(v5670), int((v5960 + v5661)))))));
                    uint v5979 = uint(max(int(v5678), int(uint(min(int(v5679), int((v5961 + v5663)))))));
                    uint v5982 = ((gridSize.y * v5974) + v5979) + ((gridSize.y * v5972) * gridSize.x);
                    uint v5984 = min((v5982 + v5682), 0x07ffffffu);
                    float4 v5985 = probeTable[v5984];
                    uint v5987 = asuint(v5985.x);
                    float4 v5988 = values15[v5984];
                    uint v5990 = v5987 >> 29u;
                    uint v5991 = (v5987 >> 29u) & 1u;
                    uint v5996 = select((0.0f < v5988.x), 0x3f800000u, 0u);
                    float v5999 = select(and((0u == v5991), (1.0f > v5988.x)), 1.0f, 0.0f);
                    if (or((1u == v5991), (0xffffffffu == v5987)))
                    {
                        v6205 = v5996;
                        v6206 = v5999;
                        v6207 = v5990;
                        v6208 = 0u;
                        v6209 = 0u;
                        v6210 = v5972;
                        v6211 = v5974;
                        v6212 = v5979;
                    }
                    else
                    {
                        precise float v6011 = (0.5f + float(v5974)) * inv2266;
                        precise float v6012 = (0.5f + float(v5972)) * inv2266;
                        precise float v6029 = (0.5f + float(v5979)) * inv2270;
                        float v6035 = mad(v6019.w, mad(v6011, 2.0f, -1.0f), v6019.y);
                        float v6036 = mad(v6019.w, mad(v6012, 2.0f, -1.0f), v6019.x);
                        float v6037 = mad(v6027, mad(v6029, 2.0f, -1.0f), v6019.z);
                        float v6038 = v6035 - v4384;
                        float v6039 = v6036 - v4383;
                        float v6040 = v6037 - v4385;
                        float v6041 = v6035 - v804;
                        float v6042 = v6036 - v802;
                        float v6044 = v6037 - v800;
                        float v6046 = mad(v6040, v6040, mad(v6039, v6039, (v6038 * v6038)));
                        float v6047 = rsqrt(v6046);
                        float v6048 = sqrt(v6046);
                        float v6049 = -v6047;
                        precise float v6050 = v6038 * v6049;
                        float v6052 = select((v6038 == 0.0f), 0.0f, v6050);
                        precise float v6054 = v6039 * v6049;
                        float v6056 = select((v6039 == 0.0f), 0.0f, v6054);
                        precise float v6058 = v6040 * v6047;
                        float v6060 = select((v6040 == 0.0f), 0.0f, v6058);
                        float v6061 = abs(v6056);
                        float v6062 = abs(v6052);
                        float v6064 = min(v6061, v6062);
                        precise float v6067 = v6064 * rcp((5.421011e-20f + max(v6061, v6062)));
                        float v6069 = select((v6064 == 0.0f), 0.0f, v6067);
                        float v6074 = mad(mad(v6069, -0.025139097f, 0.041903883f), v6069, 0.08817707f);
                        float v6076 = mad(mad(v6074, v6069, -0.24733374f), v6069, 0.0061572017f);
                        float v6079 = mad(v6076, v6069, 0.63622653f);
                        float v6080 = sqrt((1.0f - abs(v6060)));
                        bool v6088 = -0.0f < v6060;
                        float v6089 = select((v6061 < v6062), mad((-v6079), v6069, 0.99999595f), mad(v6079, v6069, 4.0675855e-06f));
                        float v6090 = -v6089;
                        float v6091 = mad(v6080, v6090, v6080);
                        float v6102 = float((1u | (10u * ((v5987 >> 7u) & 1023u))));
                        uint v6103 = select(v6088, asuint(mad(v6090, v6080, 1.0f)), asuint(v6091));
                        uint v6104 = select(v6088, asuint((1.0f - v6091)), asuint((v6089 * v6080)));
                        float v6105 = 4.0f + float((1u | (10u * (127u & v5987))));
                        float v6109 = asfloat((v6103 ^ (0x80000000u & asuint(v6056))));
                        float v6111 = asfloat((v6104 ^ (0x80000000u & asuint(v6052))));
                        float v6114 = traceParams.y * mad(4.0f, v6111, (4.0f + v6102));
                        float4 v6117 = image17.GatherRed(filter1, float2((traceParams.x * mad(4.0f, v6109, v6105)), v6114));
                        float v6123 = mad(v6044, v6044, mad(v6042, v6042, (v6041 * v6041)));
                        float v6125 = rsqrt(max(v6123, 1.1754944e-38f));
                        float v6129 = mad(v5581, (v6125 * v6042), (v4469 * (v6125 * v6041)));
                        float v6139 = frac(mad(v6109, 4.0f, 3.5f));
                        float v6141 = select((v6139 >= 1.0f), 0.99999994f, v6139);
                        float v6144 = select((abs(v6117.x) >= v6048), 1.0f, 0.0f);
                        float v6145 = select((abs(v6117.y) >= v6048), 1.0f, 0.0f) - v6144;
                        float v6147 = select((abs(v6117.w) >= v6048), 1.0f, 0.0f);
                        float v6148 = select((abs(v6117.z) >= v6048), 1.0f, 0.0f) - v6147;
                        uint v6149 = select((0u == (4u & v5990)), ((v5987 >> 17u) & 4095u), 8189u);
                        float v6151 = mad(v6148, v6141, v6147);
                        float v6153 = frac(mad(v6111, 4.0f, 3.5f));
                        float v6155 = select((v6153 >= 1.0f), 0.99999994f, v6153);
                        float v6156 = mad(v6141, v6145, v6144) - v6151;
                        float v6157 = mad((v6125 * v6044), v4420, v6129);
                        float v6161 = max(0.001f, mad(v6156, v6155, v6151)) * max(0.0f, v6157);
                        bool v6162 = select(v5943, v2398, true);

                        uint v6179;
                        if (v6162)
                        {
                            v6179 = v6149;
                        }
                        else
                        {
                            bool v6164 = 0u != v6149;
                            bool v6165 = 8189u != v6149;
                            bool v6166 = select(v926, v769, true);
                            float v6171 = select(and(v6165, and(v6164, v6166)), (v6161 * v5945), asfloat(v6149));
                            float v6175 = select(select(and(v6165, v6164), false, v6166), (v6161 * v5946), v6171);
                            uint v6176 = asuint(v6175);
                            v6179 = v6176;
                        }
                        uint v6180 = asuint(v6155);
                        uint v6181 = asuint(v6156);
                        uint v6182 = asuint(v6157);
                        uint v6186 = select(v6162, select((v6179 == v4428), 0x3f800000u, 0u), v6179);
                        float v6187 = asfloat(v6186);
                        float v6189 = select(v6162, (v6161 * v6187), v6187);
                        bool v6192 = and(v6162, and(v5944, v5564));
                        uint v6193 = select(v6192, asuint(v6161), asuint(v6189));
                        float v6194 = select(v6192, v6161, v6189);
                        uint v6199 = asuint(((24.999998f * (v6194 * v6194)) * v6194));
                        uint v6200 = select((0.2f > v6194), v6199, v6193);
                        float v6202 = asfloat(v6200) * v5999;
                        v6205 = v5996;
                        v6206 = v6202;
                        v6207 = v6193;
                        v6208 = v6200;
                        v6209 = v5996;
                        v6210 = v6180;
                        v6211 = v6181;
                        v6212 = v6182;
                    }
                }
                else
                {
                    v6205 = v5951;
                    v6206 = v5952;
                    v6207 = v5953;
                    v6208 = v5954;
                    v6209 = v5955;
                    v6210 = v5956;
                    v6211 = v5957;
                    v6212 = v5958;
                }
                uint v6213 = v5950 + 1u;
                uint v6219 = v5949 + 1u;
                bool v6221 = and((!or((v6213 > 7u), (0.01f <= asfloat(v6208)))), (v6219 < 4096u));
                if (!v6221) break;
                v5949 = v6219;
                v5950 = v6213;
                v5951 = v6205;
                v5952 = v6206;
                v5953 = v6207;
                v5954 = v6208;
                v5955 = v6209;
                v5956 = v6210;
                v5957 = v6211;
                v5958 = v6212;
            }
            uint v6223 = asuint(v5946);
            v6226 = v6205;
            v6227 = v6206;
            v6228 = v5947;
            v6229 = v6223;
            v6230 = v6207;
            v6231 = v6208;
            v6232 = v6209;
            v6233 = v6210;
            v6234 = v6211;
            v6235 = v6212;
        }
        bool v6237 = and((0.01f < v6227), v5564);
        uint v6238 = select(v6237, 0x3f800000u, 0u);
        uint v6244 = asuint((select(v6237, 1.0f, 0.0f) * asfloat(v6232)));
        uint v6246 = select(and((0.01f < asfloat(v6231)), v5564), 0x3f800000u, 0u);
        v6255 = v5660;
        v6256 = v5661;
        v6257 = v6238;
        v6258 = v6226;
        v6259 = v6246;
        v6260 = v6228;
        v6261 = v6244;
        v6262 = v6229;
        v6263 = v6230;
        v6264 = v6231;
        v6265 = v6232;
        v6266 = v6233;
        v6267 = v6234;
        v6268 = v6235;
    }
    uint v6269 = asuint(v4420);
    uint v6270 = asuint(v4385);
    uint v6272 = select(v5565, asuint(v5547), 0u);
    uint v6276 = select(and((0.0f == asfloat(v6259)), v5564), v6258, v6261);
    bool v6280 = and((0.0f == asfloat(v6257)), select(v926, v769, true));
    bool v6284 = and((1.0f < v5655), v6280);
    float v6287 = select(and((8189u != v4428), v5564), 1.0f, 0.0f);
    float v6289 = saturate((19.999996f * (-0.95f + v5655)));
    uint v6291 = asuint(select(v6284, v6289, v4383));
    float v6292 = v4332 * v6287;
    uint v6294 = asuint(select(v6284, v6292, v4384));
    float v6297 = select(v6284, (v6292 * v6289), asfloat(select(v6280, 0u, v6276)));
    uint v6298 = asuint(v6297);
    result.v6365 = v5536;
    result.v6366 = v5505;
    result.v6367 = v5534;
    result.v6368 = v6291;
    result.v6369 = v6294;
    result.v6370 = v6270;
    result.v6371 = v6269;
    result.v6372 = v4428;
    result.v6373 = v5652;
    result.v6374 = v5653;
    result.v6375 = v5654;
    result.v6376 = v6272;
    result.v6377 = v6255;
    result.v6378 = v6256;
    result.v6379 = v6298;
    result.v6380 = v6257;
    result.v6381 = v6258;
    result.v6382 = v6259;
    result.v6383 = v6260;
    result.v6384 = v6261;
    result.v6385 = v6262;
    result.v6386 = v6263;
    result.v6387 = v6264;
    result.v6388 = v6265;
    result.v6389 = v6266;
    result.v6390 = v6267;
    result.v6391 = v6268;
    return result;
}

struct ProjectShadowResult
{
    uint v7292, v7293, v7294, v7295, v7296, v7297, v7298;
    uint v7299, v7300, v7301, v7302, v7303, v7304, v7305;
    uint v7306, v7307, v7308, v7309, v7310;
};

ProjectShadowResult projectShadow(
    uint4 dispatchWords, uint dataBias, float4 v183, uint hitTag, uint lightingFlags, bool v767,
    bool v769, uint v774, float v800, float v802, float v804, bool v926, uint v1929, uint v1934,
    uint v1935, uint v1936, uint v1941, bool v1980, float v1984, float v1986, float v1988, bool v2398,
    float v4332, float hitRadius, uint v6559, uint v6564, uint v6565, uint v6566, uint v6567, uint v6568,
    uint v6569, uint v6570, uint v6571, uint v6575)
{
    ProjectShadowResult result;
    bool v6695 = select((0.0f < asfloat(v1941)), v2398, true);

    uint v6713;
    if (v6695)
    {
        v6713 = 0u;
    }
    else
    {
        float3 v6700 = asfloat(params3.Load3((272u + ((dispatchWords.y >> 4u) & 12u))));
        float v6706 = mad(v6700.z, v1988, mad(v6700.x, v1986, (v6700.y * v1984)));
        bool v6709 = and((0.0f < v6706), select(v926, v1980, true));
        uint v6710 = select(v6709, 0xffffffffu, 0u);
        v6713 = v6710;
    }
    float4 v6714 = constants1[33u];
    float4 v6719 = constants1[34u];
    float4 v6724 = constants1[35u];
    float2 v6733 = asfloat(probeData.Load2((580u + dataBias)));
    float v6734 = v6733.x;
    float v6735 = v6733.y;
    float v6739 = mad(v6714.z, v800, mad(v6714.y, v804, (v6714.x * v802)));
    float v6740 = mad(v6719.z, v800, mad(v6719.y, v804, (v6719.x * v802)));
    float v6741 = mad(v6724.z, v800, mad(v6724.y, v804, (v6724.x * v802)));
    float v6742 = v6714.w + v6739;
    float v6743 = v6719.w + v6740;
    float v6744 = v6724.w + v6741;
    float v6745 = mad(v6742, 2.0f, -1.0f);
    float v6747 = mad(v6743, 2.0f, -1.0f);
    uint v6753 = 0x7fffffffu & asuint(v6745);
    uint v6754 = 0x7fffffffu & asuint(v6747);
    bool v6756 = or((abs(v6747) > 1.0f), or((abs(v6745) > 1.0f), v2398));

    float v6772, v6773;
    uint v6774, v6775;
    if (v6756)
    {
        v6772 = 1.0f;
        v6773 = 0.0f;
        v6774 = 0u;
        v6775 = 0u;
    }
    else
    {
        float4 v6758 = image20.SampleLevel(filter2, float2(v6742, v6743), 1.0f);
        float v6759 = v6758.x;
        uint v6761 = asuint(v6758.y);
        uint v6763 = asuint(v6758.z);
        float v6767 = -0.9f + max(asfloat(v6753), asfloat(v6754));
        float v6769 = saturate((10.0f * v6767));
        v6772 = v6769;
        v6773 = v6759;
        v6774 = v6761;
        v6775 = v6763;
    }
    bool v6777 = select(v926, v1980, true);
    bool v6778 = and((0xffffffffu == v6713), v6777);
    uint v6779 = select(v6778, v6559, v6575);
    float v6783 = max(0.0f, mad(asfloat(v6774), v6744, (-v6773)));
    float v6787 = exp2((-1.442695f * min(asfloat(v6775), v6783)));
    uint4 v6788 = asuint(constants1[3u]);
    precise float v6790 = v6787 + v6735;
    float v6791 = saturate(v6790);
    float v6792 = v6734 - v6791;
    float v6793 = mad(v6792, v6772, v6791);

    uint v7238, v7239, v7241, v7242, v7243, v7244;
    uint v7245, v7246, v7247, v7248, v7249, v7250;
    uint v7251, v7252, v7253, v7254, v7255, v7256;
    uint v7257, v7258;
    if (v6788.w == 0u)
    {
        v7238 = asuint(v6744);
        v7239 = asuint(v6792);
        v7241 = v6779;
        v7242 = v7239;
        v7243 = 0x3f800000u;
        v7244 = 0x3f800000u;
        v7245 = 0x3f800000u;
        v7246 = v6774;
        v7247 = v6775;
        v7248 = v7238;
        v7249 = v6753;
        v7250 = v6754;
        v7251 = v6564;
        v7252 = v6565;
        v7253 = v6566;
        v7254 = v6567;
        v7255 = v6568;
        v7256 = v6569;
        v7257 = v6570;
        v7258 = v6571;
    }
    else
    {
        uint v6796 = dispatchWords.y & 12u;
        bool v6801 = (params1.Load((1804u + v6796)) & 32u) == 0u;
        bool v6804 = select(v926, v769, true);
        bool v6805 = or((((lightingFlags >> 28u) & 1u) == 1u), v6801);
        if (and(v6805, v6804))
        {
            v7238 = asuint(v6744);
            v7239 = asuint(v6792);
            v7241 = v6779;
            v7242 = v7239;
            v7243 = 0x3f800000u;
            v7244 = 0x3f800000u;
            v7245 = 0x3f800000u;
            v7246 = v6774;
            v7247 = v6775;
            v7248 = v7238;
            v7249 = v6753;
            v7250 = v6754;
            v7251 = v6564;
            v7252 = v6565;
            v7253 = v6566;
            v7254 = v6567;
            v7255 = v6568;
            v7256 = v6569;
            v7257 = v6570;
            v7258 = v6571;
        }
        else
        {
            float3 v6822 = asfloat(params3.Load3((272u + ((dispatchWords.y >> 4u) & 12u))));
            float v6828 = v183.w * saturate((0.25f * hitRadius));
            float v6829 = asfloat(select(v6778, (v1936 ^ 0x80000000u), v1936));
            float v6831 = asfloat(select(v6778, (v1935 ^ 0x80000000u), v1935));
            float v6833 = asfloat(select(v6778, (v1934 ^ 0x80000000u), v1934));
            float v6836 = mad((-v6822.z), v6828, mad(v6828, v6833, v800));
            float v6838 = mad((-v6822.y), v6828, mad(v6828, v6831, v804));
            float v6840 = mad((-v6822.x), v6828, mad(v6828, v6829, v802));

            uint v6873, v6874;
            if (v6695)
            {
                v6873 = 0u;
                v6874 = 0u;
            }
            else
            {
                uint v6845 = params5.Load((12u + ((dispatchWords.y >> 8u) & 12u)));
                uint v6851 = descriptors.Load((v774 + 24u));
                bool v6853 = int(v6851) < 0;
                uint v6855 = select(v6853, 0x0009423fu, (v6851 & 0x0fffffffu));
                ByteAddressBuffer v6859 = ResourceDescriptorHeap[min(v6855, 0x000f423fu)];
                uint v6862 = select(v6853, (v6851 << 4u), ((v6851 >> 26u) & 12u));
                uint v6864 = min(((((v6845 >> 16u) << 5u) | 24u) + v6862), 0x7fffffc0u);
                uint v6865 = v6859.Load(v6864);
                uint v6867 = (v6865 >> 20u) & 1u;
                uint v6870 = select(((v6865 & 0x00300000u) == 0x00200000u), 1u, 0u);
                v6873 = v6870;
                v6874 = v6867;
            }
            float4 v6875 = constants1[23u];
            float v6878 = 0.5f - (v6875.z * 0.5f);
            float4 v6879 = constants1[0u];
            float4 v6883 = constants1[1u];
            float4 v6887 = constants1[2u];
            float v6897 = mad(v6887.x, v6836, mad(v6883.x, v6838, (v6879.x * v6840)));
            float v6898 = mad(v6887.y, v6836, mad(v6883.y, v6838, (v6879.y * v6840)));
            float v6899 = mad(v6887.z, v6836, mad(v6883.z, v6838, (v6879.z * v6840)));
            float4 v6900 = constants1[9u];
            float4 v6904 = constants1[13u];
            float v6908 = mad(v6900.x, v6897, v6904.x);
            float v6909 = mad(v6900.y, v6898, v6904.y);
            float v6910 = mad(v6900.z, v6899, v6904.z);
            float v6913 = max(abs(v6908), abs(v6909));
            bool v6915 = select((v6913 < v6878), v2398, true);

            uint v6924;
            if (v6915)
            {
                v6924 = 8u;
            }
            else
            {
                bool v6920 = params1.Load((1324u + v6796)) == 0x3f800000u;
                uint v6921 = select(v6920, 9u, 8u);
                v6924 = v6921;
            }
            float4 v6925 = constants1[14u];
            float4 v6929 = constants1[15u];
            float4 v6933 = constants1[16u];
            float4 v6937 = constants1[10u];
            float4 v6941 = constants1[11u];
            float4 v6945 = constants1[12u];
            float v6950 = mad(v6937.x, v6897, v6925.x);
            float v6951 = mad(v6937.y, v6898, v6925.y);
            uint4 v6952 = asuint(constants1[40u]);
            float v6954 = mad(v6941.x, v6897, v6929.x);
            float v6955 = mad(v6941.y, v6898, v6929.y);
            float v6956 = mad(v6945.y, v6898, v6933.y);
            float v6959 = max(abs(v6950), abs(v6951));
            float v6960 = mad(v6937.z, v6899, v6925.z);
            float v6961 = mad(v6941.z, v6899, v6929.z);
            uint v6964 = select(and((v6959 < v6878), v6777), (2u | v6924), v6924);
            float v6965 = mad(v6945.x, v6897, v6933.x);
            float v6968 = max(abs(v6954), abs(v6955));
            float v6972 = max(abs(v6965), abs(v6956));
            float v6974 = mad(v6945.z, v6899, v6933.z);
            uint v6977 = select(and((v6968 < v6878), v6777), (4u | v6964), v6964);

            uint v7035;
            if (v6952.w == 0u)
            {
                v7035 = v6977;
            }
            else
            {
                float4 v6981 = constants1[37u];
                float4 v6985 = constants1[38u];
                float4 v6989 = constants1[39u];
                float v6999 = mad(v6989.x, v6836, mad(v6985.x, v6838, (v6981.x * v6840)));
                float v7000 = mad(v6989.z, v6836, mad(v6985.z, v6838, (v6981.z * v6840)));
                float v7001 = mad(v6989.w, v6836, mad(v6985.w, v6838, (v6981.w * v6840)));
                float v7005 = asfloat(v6952.z) + v7000;
                float v7007 = asfloat(v6952.w) + v7001;
                bool v7010 = select((abs((asfloat(v6952.x) + v6999)) < v7007), v2398, true);

                uint v7029;
                if (v7010)
                {
                    v7029 = 0u;
                }
                else
                {
                    float v7019 = mad(v6989.y, v6836, mad(v6985.y, v6838, (v6981.y * v6840)));
                    bool v7025 = and((abs((asfloat(v6952.y) + v7019)) < v7007), and((0.0f <= v7005), v6777));
                    uint v7026 = select(v7025, 0xffffffffu, 0u);
                    v7029 = v7026;
                }
                uint v7032 = select(and((0xffffffffu == v7029), v6777), v6977, 8u);
                v7035 = v7032;
            }
            uint v7036 = uint(firstbitlow(v7035));
            bool v7039 = 3u == v7036;
            bool v7040 = and((1u == v7036), v6777);
            float v7043 = float(int(v7036));
            float v7046 = asfloat(v6788.w) + -1.0f;
            bool v7047 = and((2u == v7036), v6777);
            float v7048 = select(v7047, v6955, select(v7040, v6951, v6909));
            float v7049 = select(v7047, v6954, select(v7040, v6950, v6908));
            float v7051 = select(v7047, v6961, select(v7040, v6960, v6910));
            bool v7052 = and(v7039, v6777);
            float v7054 = select(v7052, v6965, v7049);
            float v7055 = select(v7052, v6974, v7051);
            float v7056 = (0.5f + v7043) + select(v7052, v6956, v7048);
            bool v7057 = v7043 == v7046;
            float v7059 = select(v7047, v6968, select(v7040, v6959, v6913));
            float v7060 = select(v7052, v6972, v7059);
            float v7063 = mad(v6822.z, v1988, mad(v6822.x, v1986, (v6822.y * v1984)));
            uint4 v7064 = asuint(constants1[17u]);
            uint4 v7069 = asuint(constants1[18u]);
            uint v7076 = select(v7047, v7064.z, select(v7040, v7064.y, v7064.x));
            uint v7077 = select(v7047, v7069.z, select(v7040, v7069.y, v7069.x));
            uint v7078 = select(v7052, v7064.w, v7076);
            uint v7079 = select(v7052, v7069.w, v7077);
            bool v7080 = select(v926, v769, v767);

            uint v7099, v7100;
            if (v7080)
            {
                uint4 v7083 = asuint(constants1[20u]);
                uint v7089 = select(v7047, v7083.z, select(v7040, v7083.y, v7083.x));
                float v7091 = asfloat(select(v7052, v7083.w, v7089));
                uint v7094 = asuint((v7091 * asfloat(v7079)));
                uint v7097 = asuint((v7091 * asfloat(v7078)));
                v7099 = v7094;
                v7100 = v7097;
            }
            else
            {
                v7099 = v7079;
                v7100 = v7078;
            }
            float v7105 = 0.5f + v7054;
            float v7106 = 0.25f * v7056;
            uint4 v7107 = asuint(constants1[19u]);
            uint v7113 = select(v7047, v7107.z, select(v7040, v7107.y, v7107.x));
            float v7116 = saturate((v7063 + 1.0f));
            float v7118 = select(and((8189u == hitTag), v6777), 0.25f, 1.0f);
            float v7121 = asfloat(v7100) * v7118;
            float4 v7122 = constants1[21u];
            precise float v7126 = v7116 * rcp(v7122.x);
            float v7129 = mad((asfloat(v7099) * v7118), select((v7116 == 0.0f), 0.0f, v7126), v7121);
            float v7131 = min(v7129, asfloat(select(v7052, v7107.w, v7113)));
            bool v7133 = and((0u == v7036), and((0u != v6873), v6804));
            bool v7134 = and((0.0f < v7063), v7133);
            float v7136 = 1.0f - abs(v7063);
            float v7139 = select(v7134, mad(v7136, 7.0f, 2.25f), 0.25f);
            float v7141 = select(v7134, (mad(7.0f, v7136, 2.0f) * v7121), v7121);
            float v7144 = mad((-v7131), v7139, (v7055 - v7141));
            float4 v7145 = image38.SampleLevel(filter3, float2(v7105, v7106), 0.0f);
            float v7147 = image35.SampleCmpLevelZero(filter4, float2(v7105, v7106), v7144);
            bool v7150 = select((v7145.x < v7144), v2398, true);

            uint v7161, v7162, v7163;
            if (v7150)
            {
                v7161 = 0x3f800000u;
                v7162 = 0x3f800000u;
                v7163 = 0x3f800000u;
            }
            else
            {
                float4 v7152 = image36.SampleLevel(filter2, float2(v7105, v7106), 0.0f);
                uint v7154 = asuint(v7152.x);
                uint v7156 = asuint(v7152.y);
                uint v7158 = asuint(v7152.z);
                v7161 = v7154;
                v7162 = v7156;
                v7163 = v7158;
            }
            bool v7165 = select((0u != v6874), v2398, true);

            uint v7183, v7184, v7185;
            if (v7165)
            {
                uint v7179 = asuint(v7105);
                uint v7180 = asuint(v7063);
                uint v7181 = asuint(v7147);
                v7183 = v7180;
                v7184 = v7179;
                v7185 = v7181;
            }
            else
            {
                float v7168 = saturate((5.0f * v7063));
                float v7169 = mad(-2.0f, v7168, 3.0f);
                uint v7170 = asuint(v7169);
                float v7174 = saturate(mad((-(v7168 * v7168)), v7169, 1.0f));
                uint v7175 = asuint(v7174);
                uint v7177 = asuint((v7174 * v7147));
                v7183 = v7175;
                v7184 = v7170;
                v7185 = v7177;
            }
            bool v7189 = and(and(v7057, v6804), and((0.5f < v7060), v6777));

            uint v7223, v7224, v7225;
            if (or(v7189, v2398))
            {
                uint v7220 = asuint(hitRadius);
                uint v7221 = select(v7189, 0xffffffffu, 0u);
                v7223 = v6779;
                v7224 = v7220;
                v7225 = v7221;
            }
            else
            {
                bool v7192 = select(v7039, v2398, true);

                uint v7201;
                if (v7192)
                {
                    v7201 = 0u;
                }
                else
                {
                    uint4 v7194 = asuint(constants1[28u]);
                    uint v7198 = select(((1u & v7194.z) == 1u), 0xffffffffu, 0u);
                    v7201 = v7198;
                }
                float v7204 = asfloat(v7185);
                float v7209 = select(and((16.0f < hitRadius), v6777), 1.0f, 0.0f);
                float v7211 = select(and((0xffffffffu == v7201), v6777), 1.0f, 0.0f);
                float v7212 = mad(v7209, asfloat(v1929), v7211);
                uint v7213 = asuint(v7212);
                float v7214 = min(1.0f, v7212);
                uint v7215 = asuint(v7214);
                float v7217 = min(v7204, mad(v7214, (asfloat(v6779) - v7204), v7204));
                uint v7218 = asuint(v7217);
                v7223 = v7218;
                v7224 = v7215;
                v7225 = v7213;
            }
            uint v7226 = asuint(v6951);
            uint v7227 = asuint(v6954);
            uint v7228 = asuint(v6955);
            uint v7229 = asuint(v6965);
            uint v7230 = asuint(v6974);
            uint v7231 = asuint(v7046);
            uint v7232 = asuint(v7106);
            uint v7233 = asuint(v7144);
            uint v7234 = asuint(v7145.x);
            v7241 = v7223;
            v7242 = v7224;
            v7243 = v7161;
            v7244 = v7162;
            v7245 = v7163;
            v7246 = v7225;
            v7247 = v7183;
            v7248 = v7184;
            v7249 = v7232;
            v7250 = v7185;
            v7251 = v7233;
            v7252 = v7234;
            v7253 = v7231;
            v7254 = v7230;
            v7255 = v7227;
            v7256 = v7229;
            v7257 = v7226;
            v7258 = v7228;
        }
    }
    float v7259 = v6793 * v4332;
    float v7261 = v7259 * asfloat(v7241);

    uint v7285;
    if ((lightingFlags & 2048u) == 0u)
    {
        uint v7283 = asuint(v7259);
        v7285 = v7283;
        result.v7292 = 0u;
        result.v7293 = v7285;
        result.v7294 = v7242;
        result.v7295 = v7243;
        result.v7296 = v7244;
        result.v7297 = v7245;
        result.v7298 = v7246;
        result.v7299 = v7247;
        result.v7300 = v7248;
        result.v7301 = v7249;
        result.v7302 = v7250;
        result.v7303 = v7251;
        result.v7304 = v7252;
        result.v7305 = v7253;
        result.v7306 = v7254;
        result.v7307 = v7255;
        result.v7308 = v7256;
        result.v7309 = v7257;
        result.v7310 = v7258;
    }
    else
    {
        uint v7267 = (lightingFlags >> 7u) & 1u;
        uint v7269 = asuint((v7261 * (1.0f - asfloat(v1929))));
        uint v7272 = params1.Load((1804u + (dispatchWords.y & 12u)));
        if ((v7272 & 64u) == 0u)
        {
            v7285 = v7269;
            result.v7292 = 0u;
            result.v7293 = v7285;
            result.v7294 = v7242;
            result.v7295 = v7243;
            result.v7296 = v7244;
            result.v7297 = v7245;
            result.v7298 = v7246;
            result.v7299 = v7247;
            result.v7300 = v7248;
            result.v7301 = v7249;
            result.v7302 = v7250;
            result.v7303 = v7251;
            result.v7304 = v7252;
            result.v7305 = v7253;
            result.v7306 = v7254;
            result.v7307 = v7255;
            result.v7308 = v7256;
            result.v7309 = v7257;
            result.v7310 = v7258;
        }
        else
        {
            uint v7280 = select(and((v7267 == 1u), v6777), asuint(v7261), v7269);
            result.v7292 = v7280;
            result.v7293 = v7269;
            result.v7294 = v7242;
            result.v7295 = v7243;
            result.v7296 = v7244;
            result.v7297 = v7245;
            result.v7298 = v7246;
            result.v7299 = v7247;
            result.v7300 = v7248;
            result.v7301 = v7249;
            result.v7302 = v7250;
            result.v7303 = v7251;
            result.v7304 = v7252;
            result.v7305 = v7253;
            result.v7306 = v7254;
            result.v7307 = v7255;
            result.v7308 = v7256;
            result.v7309 = v7257;
            result.v7310 = v7258;
        }
    }
    return result;
}

// The plane rows start at byte 160 of a 512-byte light. Adding a row
// offset through 384 cannot wrap, even with the 0..12 byte view bias.
// The old wave shortcut only skipped selects when every lane chose row 6.
// Fetch the chosen row directly and keep the y product, x/z MADs, add
// and squared weights in the original order.
float planeWeight(uint base, uint bias, uint index, float3 delta)
{
    uint address = min(base + 160u + 32u * index + bias, 0x7fffffc0u);
    float4 plane = asfloat(data0.Load4(address));
    precise float d = mad(delta.z, plane.z, mad(delta.x, plane.x, delta.y * plane.y));
    precise float weight = saturate(d + plane.w);
    return weight * weight;
}

float lightPlaneMask(uint base, uint bias, uint count, float3 delta)
{
    if (count == 0u) return 1.0f;
    precise float mask = planeWeight(base, bias, 0u, delta);
    precise float repeatWeight = mask;
    [loop] for (uint i = 1u; i < min(count, 8u); ++i)
    {
        precise float weight = planeWeight(base, bias, i, delta);
        mask = (weight * mask);
    }
    // The count is a byte. Beyond the eight rows, preserve the select
    // chain's default row instead of reading the next field.
    [loop] for (uint j = 8u; j < count; ++j)
        mask = repeatWeight * mask;
    return mask;
}

struct EvaluateShadowMaskResult
{
    uint v8948;
};

EvaluateShadowMaskResult evaluateShadowMask(
    uint4 dispatchWords, uint hitTag, bool inactive, bool v767, bool v768, bool v926, uint v1929,
    bool v1980, bool v2245, bool v2399, bool v7923, float v7927, float v7931, uint v8305, uint v8308,
    uint4 v8312, float v8335, float v8336, float v8337, uint lightFlags, uint lightType)
{
    EvaluateShadowMaskResult result;
    uint2 v8379 = data0.Load2(min(((v8305 + 104u) + v8308), 0x7fffffc0u));
    uint v8380 = v8379.x;
    if (((v8379.y >> 24u) & 1u) != 0u)
    {
        result.v8948 = 0u;
    }
    else
    {
        // Each path has the same attenuation and differs only in
        // whether it contributes and which flag overrides are active.
        // Keep the last path selected for this lane, then shade it once.
        bool v8441 = select(v7923, v2399, true);
        bool enabled = !v8441;
        bool applyFlags = select(v926, v1980, true);
        bool v8586 = and(v7923, v2245);
        if (!v8586)
        {
            uint v8588 = v8380 >> 16u;
            bool v8590 = v8588 != hitTag;
            bool v8593 = !v768;
            bool v8597 = select(inactive, v8593, select(v768, v767, true));
            bool v8599 = select(v7923, select(v926, v8597, (!and(inactive, v768))), v8593);
            bool v8601 = and((v8588 != 8189u), and((v8588 != 8191u), (v8588 != 0u)));
            bool v8602 = select(v8601, v8586, v8599);
            bool v8603 = select(v8590, v8602, true);
            if (!v8603)
            {
                uint v8608 = (lightType >> 9u) & 511u;
                bool v8616 = select(v7923, and(v768, or(and(v926, (!v767)), inactive)), v768);
                bool v8617 = select(v8601, v8441, v8616);
                bool v8618 = or((511u == v8608), (((v8379.y >> 25u) & 1u) != 0u));

                uint v8644;
                if (and(v8618, v8617))
                {
                    v8644 = 0u;
                }
                else
                {
                    uint v8624 = data0.Load(min(((v8305 + 96u) + v8308), 0x7fffffc0u));
                    bool v8629 = 0.99f >= (0.003921569f * float((v8624 >> 24u)));
                    if (and(v8629, v8617))
                    {
                        v8644 = 0u;
                    }
                    else
                    {
                        uint v8635 = (v8608 * 136u) + ((dispatchWords.y >> 26u) & 12u);
                        uint v8640 = select((((data1.Load(v8635) >> 7u) & 1u) != 0u), 0xffffffffu, 0u);
                        v8644 = v8640;
                    }
                }
                bool v8646 = select((0xffffffffu == v8644), v8602, true);
                enabled = !v8646;
                applyFlags = v8617;
            }
            bool v8791 = or(v926, inactive);
            bool v8793 = select(v7923, select(v8791, v768, true), v768);
            bool v8796 = select(v8601, or(v8590, v8586), select(v8590, v8793, v8586));
            if (!v8796)
            {
                bool v8807 = select(v8601, false, select(v7923, and(v8791, v8593), v8593));
                bool v8808 = select(v8590, v8807, v8441);
                enabled = true;
                applyFlags = v8808;
            }
        }
        result.v8948 = 0u;
        if (enabled)
        {
            uint gain = select(and((lightFlags & 0x00100000u) != 0u, applyFlags), v1929, 0x3f800000u);
            gain = select(and((lightFlags & 0x00200000u) != 0u, applyFlags), asuint(asfloat(gain) * v7927), gain);
            if ((lightFlags & 0x01000000u) != 0u)
            {
                uint count = data0.Load(min(v8305 + 60u + v8308, 0x7fffffc0u)) >> 24u;
                float mask = lightPlaneMask(v8305, v8308, count, -float3(v8336, v8335, v8337));
                mask = select(and((lightFlags & 0x08000000u) != 0u, applyFlags), 1.0f - mask, mask);
                gain = asuint(mask * asfloat(gain));
            }
            float strength = f16tof32(32736u & (lightType >> 17u)) * asfloat(gain);
            float scale = rcp(max(0.0001f, v7931));
            result.v8948 = asuint(strength * saturate(scale * f16tof32(v8312.w)));
        }
    }
    return result;
}

struct ShadeMaskedLightResult
{
    uint v10478, v10479, v10480, v10481, v10482, v10483, v10484;
    uint v10485, v10486, v10487, v10488, v10489, v10490;
};

ShadeMaskedLightResult shadeMaskedLight(
    uint4 dispatchWords, uint dataBias, uint hitTag, bool inactive, bool v767, bool v768, float v800,
    float v802, float v804, float v848, bool v926, uint v1929, bool v1980, float v1984, float v1986,
    float v1988, bool v2245, bool v2399, float v7901, bool v7915, bool v7917, float v7922, bool v7923,
    float v7927, float v7931, bool v7932, float v7935, bool v7936, float v7938, float v7941, float v7944,
    float v7947, uint v8251, uint v8254, uint v8255, uint v8256, uint v8295)
{
    ShadeMaskedLightResult result;
    uint v8305 = (v8251 + v8295) << 9u;
    uint v8308 = (dispatchWords.y >> 28u) & 12u;
    uint v8309 = 0x7fffffc0u - v8308;
    uint4 v8312 = data0.Load4((min((v8305 | 32u), v8309) + v8308));
    uint v8317 = v8305 + v8308;
    float3 v8319 = asfloat(data0.Load3(min(v8317, 0x7fffffc0u)));
    uint v8324 = (v8305 + 16u) + v8308;
    uint3 v8326 = data0.Load3(min(v8324, 0x7fffffc0u));
    float v8330 = f16tof32((v8312.x >> 16u));
    float v8333 = f16tof32((v8326.y >> 16u));
    float v8335 = v8319.y - v804;
    float v8336 = v8319.x - v802;
    float v8337 = v8319.z - v800;
    float v8338 = f16tof32(v8312.x);
    float v8340 = f16tof32(v8326.y);
    float v8345 = f16tof32(v8312.y);
    float v8346 = mad(v8345, v8345, mad(v8338, v8338, (v8330 * v8330)));
    float v8347 = f16tof32(v8326.z);
    float v8348 = mad(v8347, v8347, mad(v8340, v8340, (v8333 * v8333)));
    float v8351 = rsqrt(max(v8346, 1.1754944e-38f));
    float v8352 = mad(v8337, v8337, mad(v8336, v8336, (v8335 * v8335)));
    float v8354 = rsqrt(max(v8348, 1.1754944e-38f));
    float v8355 = v8351 * v8338;
    float v8356 = v8351 * v8345;
    float v8358 = rsqrt(max(v8352, 1.1754944e-38f));
    float v8359 = v8351 * v8330;
    float v8360 = v8354 * v8347;
    float v8361 = v8354 * v8340;
    float v8362 = v8354 * v8333;
    float v8367 = mad(v8356, v8362, (-(v8359 * v8360)));
    float v8369 = mad(v8355, v8360, (-(v8356 * v8361)));
    float v8371 = mad(v8359, v8361, (-(v8355 * v8362)));
    float v8372 = v8358 * v8337;
    float v8373 = v8358 * v8335;
    float v8374 = v8358 * v8336;
    // The separately clamped +24 word aliases +16 at the ceiling.
    uint lightFlags = v8324 >= 0x7fffffc0u ? v8326.x : v8326.z;
    uint lightType = v8326.x;

    uint v8948;
    if ((v8326.z & 0x00020000u) != 0u)
    {
        v8948 = 0u;
    }
    else
    {
        EvaluateShadowMaskResult evaluateShadowMaskResult = evaluateShadowMask(
            dispatchWords, hitTag, inactive, v767, v768, v926, v1929, v1980, v2245, v2399, v7923, v7927,
            v7931, v8305, v8308, v8312, v8335, v8336, v8337, lightFlags, lightType);
        v8948 = evaluateShadowMaskResult.v8948;
    }
    uint v8949 = asuint(v8336);
    uint v8950 = asuint(v8360);
    uint v8951 = asuint(v8361);
    uint v8952 = asuint(v8362);
    float v8953 = sqrt(v8352);
    uint v8954 = asuint(v8373);
    uint v8955 = asuint(v8374);
    float v8961 = asfloat(v8948);

    float v10429, v10430, v10431, v10432;
    uint v10433, v10434, v10435, v10436, v10437, v10438;
    uint v10439, v10440;
    float v10441, v10442, v10443, v10444;
    if (or((0.0f < v8961), (0.0f > v8961)))
    {
        uint v8970 = (lightType >> 9u) & 511u;

        uint v9183;
        float v9184;
        if (v8970 != 511u)
        {
            uint v8976 = v8970 * 136u;
            float v8978 = mad(v1988, v8372, mad(v1986, v8374, (v1984 * v8373)));
            uint v8981 = (dispatchWords.y >> 26u) & 12u;
            uint v8982 = v8976 + v8981;
            uint v8983 = data1.Load(v8982);
            bool v8986 = and((0.0f >= v8978), and(v7932, v2245));

            float v9171;
            if ((v8983 & 3u) == 3u)
            {
                float4 v9101 = asfloat(data1.Load4(((v8976 + 48u) + v8981)));
                float3 v9107 = asfloat(probeData.Load3((220u + dataBias)));
                float4 v9112 = asfloat(data1.Load4(((v8976 + 16u) + v8981)));
                float4 v9119 = asfloat(data1.Load4(((v8976 + 32u) + v8981)));
                float v9131 = v9107.y + (v9101.z + v804);
                float v9132 = v9107.x + (v9101.y + v802);
                float v9133 = v9107.z + (v9101.w + v800);
                float v9141 = mad(v9101.x, v9133, mad(v9119.z, v9132, (v9119.w * v9131)));
                float3 v9143 = asfloat(data1.Load3(((v8976 + 92u) + v8981)));
                float v9146 = mad(v9133, v9133, mad(v9132, v9132, (v9131 * v9131)));
                float v9148 = rcp(v9141);
                float v9149 = mad(v9112.z, v9133, mad(v9112.x, v9132, (v9112.y * v9131)));
                float v9150 = mad(v9119.y, v9133, mad(v9112.w, v9132, (v9119.x * v9131)));
                precise float v9152 = v9149 * v9148;
                precise float v9155 = v9150 * v9148;
                float v9160 = mad(select((v9150 == 0.0f), 0.0f, v9155), 0.5f, 0.5f);
                float v9161 = mad(select((v9149 == 0.0f), 0.0f, v9152), -0.5f, 0.5f);
                float v9163 = mad(v9143.x, (sqrt(v9146) - select(v8986, 0.075f, 0.0f)), (-v9143.z));
                uint v9164 = data1.Load(((v8976 + 4u) + v8981)) & 0x07ffffffu;
                Texture2D<float4> v9167 = ResourceDescriptorHeap[min(v9164, 0x0009423eu)];
                float v9168 = v9167.SampleCmpLevelZero(filter4, float2(v9161, v9160), v9163);
                v9171 = v9168;
            }
            else
            {
                float3 v8993 = asfloat(data1.Load3((v8982 + 92u)));
                float4 v8996 = asfloat(data1.Load4(((v8976 + 48u) + v8981)));
                float3 v9003 = asfloat(probeData.Load3((220u + dataBias)));
                float4 v9009 = asfloat(data1.Load4(((v8976 + 16u) + v8981)));
                float4 v9016 = asfloat(data1.Load4(((v8976 + 32u) + v8981)));
                float v9024 = v9003.y + (v8996.z + v804);
                float v9025 = v9003.x + (v8996.y + v802);
                float v9026 = v9003.z + (v8996.w + v800);
                float v9034 = mad(v9009.z, v9026, mad(v9009.x, v9025, (v9009.y * v9024)));
                float v9035 = mad(v9016.y, v9026, mad(v9009.w, v9025, (v9016.x * v9024)));
                float v9036 = mad(v8996.x, v9026, mad(v9016.z, v9025, (v9016.w * v9024)));
                float v9039 = mad(v9036, v9036, mad(v9035, v9035, (v9034 * v9034)));
                float v9041 = rsqrt(max(v9039, 1.1754944e-38f));
                float v9044 = (-v9034) * v9041;
                float v9046 = (-v9035) * v9041;
                float v9048 = (-v9036) * v9041;
                float v9051 = abs(v9044);
                float v9052 = abs(v9046);
                float v9053 = abs(v9048);
                bool v9056 = and((v9053 >= v9051), (v9053 >= v9052));
                bool v9057 = v9052 >= v9051;
                bool v9058 = v9048 < 0.0f;
                bool v9059 = v9046 < 0.0f;
                bool v9060 = v9044 < 0.0f;
                uint v9064 = select(v9057, select(v9059, 3u, 2u), select(v9060, 1u, 0u));
                float v9067 = select(v9056, v9048, select(v9057, v9046, v9044));
                float v9069 = -v9046;
                float v9070 = -v9048;
                float v9072 = select(v9057, select(v9059, v9070, v9048), v9069);
                float v9075 = mad(v8993.x, (sqrt(v9039) - select(v8986, 0.075f, 0.0f)), (-v8993.z));
                float v9080 = rcp(abs((v9067 * 2.0f)));
                float v9084 = select(v9057, v9044, select(v9060, v9048, v9070));
                float v9085 = select(v9056, select(v9058, (-v9044), v9044), v9084);
                uint v9086 = select(v9056, select(v9058, 5u, 4u), v9064) >> ((v8983 >> 6u) & 1u);
                float v9088 = mad(v9080, select(v9056, v9069, v9072), 0.5f);
                uint v9090 = data1.Load(((v8976 + 4u) + v8981)) & 0x07ffffffu;
                Texture2DArray<float4> v9093 = ResourceDescriptorHeap[min(v9090, 0x0009423eu)];
                float v9094 = v9093.SampleCmpLevelZero(filter4, float3(mad(v9080, v9085, 0.5f), v9088, float(v9086)), v9075);
                v9171 = v9094;
            }
            uint v9173 = v8305 + 96u;
            uint v9177 = data0.Load(min((v9173 + v8308), 0x7fffffc0u));
            float v9181 = mad((0.003921569f * (-1.0f + v9171)), float((v9177 >> 24u)), 1.0f);
            v9183 = v9173;
            v9184 = v9181;
        }
        else
        {
            uint v8973 = v8305 + 96u;
            v9183 = v8973;
            v9184 = 1.0f;
        }
        uint v9189 = data0.Load(min((v9183 + v8308), 0x7fffffc0u));
        float v9193 = mad((0.003921569f * (-1.0f + v9184)), float((v9189 >> 24u)), 1.0f);
        float v9194 = v9193 * v8961;
        if (abs(v9194) > 0.0f)
        {
            uint v9199 = lightFlags >> 30u;
            float v9204 = f16tof32(v8312.w);
            float v9205 = v9204 * v9204;
            float v9208 = mad(v8337, v8360, mad(v8336, v8361, (v8335 * v8362)));
            float v9209 = mad(v1988, v8372, mad(v1986, v8374, (v1984 * v8373)));
            float4 v9212 = asfloat(data0.Load4(min(((v8305 + 48u) + v8308), 0x7fffffc0u)));
            uint v9214 = asuint(v9212.x);
            float v9215 = v9212.y;
            uint v9218 = asuint(v9212.w);
            float4 v9221 = asfloat(data0.Load4(min(((v8305 + 80u) + v8308), 0x7fffffc0u)));
            uint v9223 = asuint(v9221.x);
            float v9224 = v9221.y;
            float v9226 = v9221.w;
            uint v9227 = v9214 & 0x00ffffffu;
            bool v9228 = v9227 != 0u;
            float v9229 = f16tof32(v9218);
            uint v9233 = data0.Load(min(((v8305 + 76u) + v8308), 0x7fffffc0u));
            uint v9235 = v9233 & 0x00ffffffu;
            bool v9236 = v9235 != 0u;
            uint2 v9240 = data0.Load2(min(((v8305 + 64u) + v8308), 0x7fffffc0u));
            uint3 v9249 = data0.Load3(min(((v8305 + 112u) + v8308), 0x7fffffc0u));
            float v9254 = float(((lightType >> 18u) & 15u));
            float v9256 = f16tof32(v9249.z);
            float v9257 = f16tof32((v9249.z >> 16u));
            uint v9258 = v9249.y >> 16u;
            float v9287 = abs(v9209);
            float v9288 = sqrt(v9287);

            float v10264;
            uint v10265, v10266;
            float v10267, v10268, v10269, v10270, v10271, v10272;
            float v10273;
            if (v9199 != 1u)
            {
                bool sampleCube = false;

                float v9808, v9809, v9810, v9811;
                uint v9812;
                float v9813, v9814;
                uint v9815;
                float v9816, v9817, v9818, v9819;
                uint v9820;
                if (v9199 != 0u)
                {
                    float v9601 = f16tof32((v8312.w >> 16u));
                    if (v9199 != 2u)
                    {
                        uint v10254, v10255;
                        float v10256, v10257, v10258, v10259, v10260, v10261;
                        float v10262;
                        if (-0.0f > v9208)
                        {
                            float v9857 = f16tof32(v8312.w);
                            uint v9858 = asuint(v9857);
                            uint v9859 = asuint(v9601);
                            uint v9860 = v9223 >> 16u;
                            float v9866 = -v8336;
                            float v9877 = -v8337;
                            float v9878 = mad(v9877, v8356, mad(v9866, v8355, (-(v8335 * v8359))));
                            float v9879 = mad(v9877, v8371, mad(v9866, v8367, (-(v8335 * v8369))));
                            float v9881 = mad(v8356, v9857, (-(v8371 * v9601)));
                            bool v9884 = 0.0f <= v9878;
                            float v9885 = -v9879;
                            float v9886 = -v8335;
                            float v9891 = mad(v8355, v9857, (-(v8367 * v9601)));
                            float v9895 = mad(v8359, v9857, (-(v8369 * v9601)));
                            float v9898 = mad((-v8369), v9601, mad(v9857, (-v8359), v8335));
                            float v9899 = asfloat(select(v9884, v9858, (v9858 ^ 0x80000000u)));
                            float v9900 = -v9899;
                            float v9901 = mad(v9900, v8359, mad(v9885, v8369, v9886));
                            float v9902 = mad(v9900, v8355, mad(v9885, v8367, v9866));
                            float v9903 = mad(v9900, v8356, mad(v9885, v8371, v9877));
                            float v9904 = v9895 + v8335;
                            float v9907 = mad((-v8367), v9601, mad(v9857, (-v8355), v8336));
                            float v9909 = -v9878;
                            float v9912 = v9881 + v8337;
                            float v9913 = v8337 - v9881;
                            float v9914 = v9891 + v8336;
                            float v9916 = mad(v9903, v9903, mad(v9902, v9902, (v9901 * v9901)));
                            float v9918 = mad((-v8371), v9601, mad(v9857, (-v8356), v8337));
                            float v9920 = mad(v8369, v9601, mad(v8359, v9857, v8335));
                            float v9923 = rsqrt(max(v9916, 1.1754944e-38f));
                            bool v9924 = 0.0f <= v9879;
                            float v9925 = mad(v9918, v9918, mad(v9907, v9907, (v9898 * v9898)));
                            float v9927 = mad(v9912, v9912, mad(v9914, v9914, (v9904 * v9904)));
                            float v9928 = mad(v8367, v9601, mad(v8355, v9857, v8336));
                            float v9931 = rsqrt(max(v9925, 1.1754944e-38f));
                            float v9932 = mad(v8371, v9601, mad(v8356, v9857, v8337));
                            float v9939 = asfloat(select(v9924, v9859, (v9859 ^ 0x80000000u)));
                            float v9940 = -v9939;
                            float v9941 = mad(v9940, v8369, mad(v9909, v8359, v9886));
                            float v9943 = v8335 - v9895;
                            float v9944 = mad(v9940, v8367, mad(v9909, v8355, v9866));
                            float v9945 = mad(v9932, v9932, mad(v9928, v9928, (v9920 * v9920)));
                            float v9947 = mad((v9923 * v9902), v8355, ((v9923 * v9901) * v8359));
                            float v9949 = rsqrt(max(v9927, 1.1754944e-38f));
                            float v9950 = v9931 * v9907;
                            float v9951 = mad(v9940, v8371, mad(v9909, v8356, v9877));
                            float v9953 = v9931 * v9918;
                            float v9955 = rsqrt(max(v9945, 1.1754944e-38f));
                            float v9956 = v8336 - v9891;
                            float v9958 = mad(v9951, v9951, mad(v9944, v9944, (v9941 * v9941)));
                            float v9959 = v9931 * v9898;
                            float v9960 = v9949 * v9912;
                            float v9961 = v9949 * v9904;
                            float v9962 = v9949 * v9914;
                            float v9968 = rsqrt(max(v9958, 1.1754944e-38f));
                            float v9970 = v9955 * v9932;
                            float v9972 = mad(v9962, v9953, (-(v9960 * v9950)));
                            float v9973 = mad(v9913, v9913, mad(v9956, v9956, (v9943 * v9943)));
                            float v9975 = mad(v9960, v9959, (-(v9961 * v9953)));
                            float v9976 = v9955 * v9928;
                            float v9977 = v9955 * v9920;
                            float v9980 = rsqrt(max(v9973, 1.1754944e-38f));
                            float v9983 = mad(v9961, v9950, (-(v9962 * v9959)));
                            uint v9987 = asuint(mad((v9923 * v9903), v8356, v9947));
                            float v9989 = mad(v9976, v9960, (-(v9970 * v9962)));
                            float v9992 = mad(v9983, v9983, mad(v9975, v9975, (v9972 * v9972)));
                            float v9994 = v9980 * v9913;
                            float v9996 = mad(v9970, v9961, (-(v9977 * v9960)));
                            float v9999 = rsqrt(max(v9992, 1.1754944e-38f));
                            float v10002 = v9980 * v9943;
                            float v10003 = v9980 * v9956;
                            float v10006 = mad(v9977, v9962, (-(v9976 * v9961)));
                            float v10008 = mad((v9968 * v9944), v8367, ((v9968 * v9941) * v8369));
                            float v10010 = v9999 * v9975;
                            float v10011 = mad(v10006, v10006, mad(v9996, v9996, (v9989 * v9989)));
                            float v10013 = mad(v10003, v9970, (-(v9994 * v9976)));
                            float v10016 = mad(v9994, v9977, (-(v10002 * v9970)));
                            float v10019 = rsqrt(max(v10011, 1.1754944e-38f));
                            float v10023 = mad(v10002, v9976, (-(v10003 * v9977)));
                            float v10026 = mad(v10002, v9953, (-(v9994 * v9959)));
                            float v10028 = mad(v9994, v9950, (-(v10003 * v9953)));
                            float v10030 = v9999 * v9972;
                            float v10032 = mad(v10003, v9959, (-(v10002 * v9950)));
                            float v10033 = v10019 * v9989;
                            float v10035 = mad(v10023, v10023, mad(v10016, v10016, (v10013 * v10013)));
                            float v10036 = v9999 * v9983;
                            float v10037 = v10019 * v9996;
                            float v10041 = rsqrt(max(v10035, 1.1754944e-38f));
                            uint v10043 = asuint(mad((v9968 * v9951), v8371, v10008));
                            float v10044 = v10019 * v10006;
                            float v10046 = mad(v10032, v10032, mad(v10026, v10026, (v10028 * v10028)));
                            float v10049 = mad(v10036, v10044, mad(v10010, v10037, (v10030 * v10033)));
                            float v10051 = rsqrt(max(v10046, 1.1754944e-38f));
                            float v10052 = v10041 * v10013;
                            float v10053 = v10041 * v10016;
                            float v10054 = v10041 * v10023;
                            float v10055 = abs(v10049);
                            uint v10058 = select(v9924, (v10043 ^ 0x80000000u), v10043);
                            float v10062 = mad(mad(-0.0043601324f, v10055, 0.019467467f), v10055, -0.045130268f);
                            float v10063 = v10051 * v10028;
                            float v10065 = v10051 * v10026;
                            float v10069 = mad(v10044, v10054, mad(v10037, v10053, (v10033 * v10052)));
                            float v10071 = v10051 * v10032;
                            float v10072 = sqrt((1.0f - v10055));
                            float v10074 = abs(v10069);
                            float v10077 = mad(mad(v10062, v10055, 0.08797309f), v10055, -0.21453293f);
                            uint4 v10079 = data0.Load4(min(v8317, 0x7fffffc0u));
                            uint4 v10082 = data0.Load4(min(v8324, 0x7fffffc0u));
                            float v10084 = mad(v10054, v10071, mad(v10053, v10065, (v10052 * v10063)));
                            float v10085 = mad(mad(-0.0043601324f, v10074, 0.019467467f), v10074, -0.045130268f);
                            float v10086 = mad(v10071, v10036, mad(v10065, v10010, (v10063 * v10030)));
                            float v10088 = mad(v10077, v10055, 1.5707964f);
                            float v10089 = abs(v10084);
                            float v10092 = abs(v10086);
                            float v10094 = sqrt((1.0f - v10074));
                            float v10098 = mad(mad(v10085, v10074, 0.08797309f), v10074, -0.21453293f);
                            float v10099 = mad(mad(-0.0043601324f, v10089, 0.019467467f), v10089, -0.045130268f);
                            float v10102 = mad(v10098, v10074, 1.5707964f);
                            float v10105 = mad(mad(-0.0043601324f, v10092, 0.019467467f), v10092, -0.045130268f);
                            float v10106 = sqrt((1.0f - v10089));
                            float v10110 = mad(mad(v10099, v10089, 0.08797309f), v10089, -0.21453293f);
                            float v10111 = select((-0.0f > v10049), (v10088 * v10072), mad((-v10088), v10072, 3.1415927f));
                            float v10115 = f16tof32(v10079.w) * v8352;
                            float v10116 = mad(v10110, v10089, 1.5707964f);
                            float v10118 = mad(mad(v10105, v10092, 0.08797309f), v10092, -0.21453293f);
                            float v10120 = select((-0.0f > v10069), (v10102 * v10094), mad((-v10102), v10094, 3.1415927f));
                            float v10125 = sqrt((1.0f - v10092));
                            float v10135 = mad(v10118, v10092, 1.5707964f);
                            float v10136 = mad(v1988, v9960, mad(v1986, v9962, (v1984 * v9961)));
                            float v10137 = asfloat(select(v9884, (v9987 ^ 0x80000000u), v9987));
                            float v10141 = mad(v10137, f16tof32(v10082.w), f16tof32((v10082.w >> 16u)));
                            float v10142 = saturate(v10141);
                            float v10146 = mad(v1988, v9953, mad(v1986, v9950, (v1984 * v9959)));
                            float v10151 = mad(asfloat(v10058), f16tof32(v8312.z), f16tof32((v8312.z >> 16u)));
                            float v10152 = saturate(v10151);
                            float v10153 = select((-0.0f > v10084), (v10116 * v10106), mad((-v10116), v10106, 3.1415927f));
                            float v10156 = (v9221.z * v9194) * saturate(mad(v8352, v9229, v9212.z));
                            float v10163 = mad(v1988, v9970, mad(v1986, v9976, (v1984 * v9977)));
                            float v10164 = saturate(mad((-v10115), v10115, 1.0f)) * v10142;
                            float v10165 = mad(v1988, v9994, mad(v1986, v10003, (v1984 * v10002)));
                            float v10168 = v10164 * v10152;
                            float v10171 = select((-0.0f > v10086), (v10135 * v10125), mad((-v10135), v10125, 3.1415927f));
                            float v10172 = (((-6.2831855f + v10111) + v10120) + v10153) + v10171;
                            float v10177 = (saturate(v10136) + saturate(v10146)) + saturate(v10163);
                            float v10179 = (v10156 * mad(-2.0f, v10142, 3.0f)) * mad(v10152, -2.0f, 3.0f);
                            float v10188 = (saturate((-v10136)) + saturate((-v10146))) + saturate((-v10163));
                            float v10191 = (v10179 * (v10168 * v10168)) * max(0.0f, v10172);
                            float v10192 = mad(4.0f, saturate(v9209), (v10177 + saturate(v10165)));
                            float v10196 = (0.07957747f * v10191) * (v10188 + saturate((-v10165)));
                            float v10197 = (0.039788734f * v10191) * v10192;
                            float v10200 = 1.0f - v9208;
                            float v10205 = rcp(v10200);

                            float v10223, v10224, v10225;
                            if (v9228)
                            {
                                precise float v10206 = v10205 * 0.5f;
                                float v10208 = (v9879 * f16tof32(v9860)) * f16tof32(v9249.x);
                                float v10211 = (v9878 * f16tof32(v9223)) * f16tof32((v9249.x >> 16u));
                                float v10214 = mad((-v10211), v10206, 0.5f);
                                Texture2D<float4> v10217 = ResourceDescriptorHeap[min(v9227, 0x0009423eu)];
                                float4 v10218 = v10217.SampleLevel(filter2, float2(mad(v10208, v10206, 0.5f), v10214), 0.0f);
                                float v10219 = v10218.x;
                                float v10220 = v10218.y;
                                float v10221 = v10218.z;
                                v10223 = v10219;
                                v10224 = v10220;
                                v10225 = v10221;
                            }
                            else
                            {
                                v10223 = 1.0f;
                                v10224 = 1.0f;
                                v10225 = 1.0f;
                            }
                            uint v10226 = asuint(v10191);
                            uint v10227 = asuint(v10196);
                            if (v9236)
                            {
                                float v10240 = (-0.5f * v9208) * (f16tof32(v9860) + f16tof32(v9223));
                                float v10242 = mad((v9879 * f16tof32(v9249.y)), v10205, v9256);
                                float v10244 = mad((-(v9878 * f16tof32(v9258))), v10205, v9257);
                                Texture2D<float4> v10248 = ResourceDescriptorHeap[min(v9235, 0x0009423eu)];
                                float4 v10249 = v10248.SampleLevel(filter1, float2(v10242, v10244), (saturate(v10240) * v9254));
                                float v10250 = v10249.x;
                                float v10251 = v10249.y;
                                float v10252 = v10249.z;
                                v10254 = v10227;
                                v10255 = v10226;
                                v10256 = v10197;
                                v10257 = v10223;
                                v10258 = v10224;
                                v10259 = v10225;
                                v10260 = v10250;
                                v10261 = v10251;
                                v10262 = v10252;
                            }
                            else
                            {
                                v10254 = v10227;
                                v10255 = v10226;
                                v10256 = v10197;
                                v10257 = v10223;
                                v10258 = v10224;
                                v10259 = v10225;
                                v10260 = 1.0f;
                                v10261 = 1.0f;
                                v10262 = 1.0f;
                            }
                        }
                        else
                        {
                            v10254 = 0u;
                            v10255 = 0u;
                            v10256 = 0.0f;
                            v10257 = 1.0f;
                            v10258 = 1.0f;
                            v10259 = 1.0f;
                            v10260 = 1.0f;
                            v10261 = 1.0f;
                            v10262 = 1.0f;
                        }
                        v10264 = v8352;
                        v10265 = v10254;
                        v10266 = v10255;
                        v10267 = v10256;
                        v10268 = v10257;
                        v10269 = v10258;
                        v10270 = v10259;
                        v10271 = v10260;
                        v10272 = v10261;
                        v10273 = v10262;
                    }
                    else
                    {
                        float v9604 = v9601 * v8362;
                        float v9605 = v9601 * v8361;
                        float v9606 = v9601 * v8360;
                        float v9609 = mad(v9606, v9606, mad(v9605, v9605, (v9604 * v9604)));
                        float4 v9611 = asfloat(data0.Load4(min(v8317, 0x7fffffc0u)));
                        float v9618 = mad(-0.5f, v9601, -0.0f);
                        float v9619 = mad(v8362, v9618, v9611.y);
                        float v9620 = mad(v8361, v9618, v9611.x);
                        float v9621 = mad(v8360, v9618, v9611.z);
                        float v9626 = mad((v802 - v9620), v9605, ((v804 - v9619) * v9604));
                        float v9627 = mad((v800 - v9621), v9606, v9626);
                        precise float v9628 = v9627 * rcp(v9609);
                        float v9631 = saturate(select((v9627 == 0.0f), 0.0f, v9628));
                        float v9632 = mad(v9631, v9604, v9619);
                        float v9633 = mad(v9631, v9605, v9620);
                        float v9634 = mad(v9631, v9606, v9621);
                        float v9635 = v9632 - v804;
                        float v9636 = v9633 - v802;
                        float v9637 = v9634 - v800;
                        float v9642 = mad(v9637, v9637, mad(v9636, v9636, (v9635 * v9635)));
                        float v9644 = rsqrt(max(v9642, 1.1754944e-38f));
                        precise float v9651 = v9205 * rcp((v9642 + v7935));
                        float v9653 = select((v9205 == 0.0f), 0.0f, v9651);
                        float v9654 = mad(v1986, (v9636 * v9644), (v1984 * (v9635 * v9644)));
                        float v9658 = mad(v1988, (v9637 * v9644), v9654);
                        float v9659 = 0.003921569f * float((v9214 >> 24u));
                        uint v9662 = asuint(sqrt(abs(v9658)));
                        float v9664 = saturate(mad(0.01010101f, rsqrt(v9653), -0.01010101f));
                        float v9666 = mad(v9659, (v9611.y - v9632), v9635);
                        float v9671 = mad(v9659, (v9611.x - v9633), v9636);
                        float v9673 = mad(v9659, (v9611.z - v9634), v9637);
                        uint v9675 = select((0.0f > v9658), (v9662 ^ 0x80000000u), v9662);
                        float4 v9679 = image8.SampleLevel(filter2, float2(mad(asfloat(v9675), 0.5f, 0.5f), sqrt(v9664)), 0.0f);
                        float v9683 = v9642 * f16tof32(asuint(v9611.w));
                        float v9686 = saturate(mad((-v9683), v9683, 1.0f));
                        float v9691 = ((v9686 * v9686) * v9194) * saturate(mad(v9229, v9642, v9212.z));
                        float v9697 = mad((-v8356), v9673, (-mad(v8355, v9671, (v8359 * v9666))));
                        float v9698 = (v9221.z * v9653) * v9691;
                        float v9699 = mad(v8371, v9673, mad(v8367, v9671, (v8369 * v9666)));
                        float v9700 = mad(v8360, v9673, mad(v8361, v9671, (v8362 * v9666)));
                        float v9701 = v9698 * v9679.x;
                        float v9702 = v9698 * v9679.y;
                        float v9707 = abs(v9700);
                        float v9705 = abs(v9699);
                        bool v9708 = v9707 >= v9705;
                        float v9706 = abs(v9697);
                        bool v9709 = v9707 >= v9706;
                        bool v9710 = and(v9708, v9709);
                        bool v9711 = v9706 >= v9705;
                        float v9712 = select(v9711, v9697, v9699);
                        float v9713 = select(v9710, v9700, v9712);
                        float v9714 = v9713 * 2.0f;
                        float v9728 = abs(v9714);
                        float v9729 = rcp(v9728);

                        float v9768, v9769, v9770;
                        if (v9228)
                        {
                            bool v9715 = v9700 < 0.0f;
                            bool v9716 = v9699 < 0.0f;
                            float v9718 = -v9700;
                            float v9721 = select(v9711, v9699, select(v9716, v9700, v9718));
                            float v9722 = select(v9710, select(v9715, (-v9699), v9699), v9721);
                            bool v9723 = v9697 < 0.0f;
                            float v9724 = -v9697;
                            float v9726 = select(v9711, select(v9723, v9718, v9700), v9724);
                            uint v9733 = select(v9711, select(v9723, 3u, 2u), select(v9716, 1u, 0u));
                            uint v9734 = select(v9710, select(v9715, 5u, 4u), v9733);
                            precise float v9735 = v9722 * v9729;
                            precise float v9737 = select(v9710, v9724, v9726) * v9729;
                            TextureCube<float4> v9741 = ResourceDescriptorHeap[min(v9227, 0x0009423eu)];
                            float v9742 = mad((v9735 + 1.5f), 2.0f, -3.0f);
                            float v9743 = mad((v9737 + 1.5f), 2.0f, -3.0f);
                            float v9744 = -v9742;
                            float v9745 = -v9743;
                            bool v9746 = v9734 == 1u;
                            bool v9748 = v9734 == 2u;
                            bool v9749 = v9734 == 3u;
                            bool v9751 = v9734 == 4u;
                            float v9753 = select(or(v9751, or(v9749, v9748)), v9742, select(v9746, -1.0f, 1.0f));
                            bool v9754 = v9734 == 5u;
                            float v9757 = select(v9749, -1.0f, select(v9748, 1.0f, v9745));
                            float v9759 = select(v9748, v9743, select(v9746, v9742, v9744));
                            float v9761 = select(v9751, 1.0f, select(v9749, v9745, v9759));
                            float v9762 = select(v9754, -1.0f, v9761);
                            float4 v9763 = v9741.SampleLevel(filter2, float3(select(v9754, v9744, v9753), v9757, v9762), 0.0f);
                            float v9764 = v9763.x;
                            float v9765 = v9763.y;
                            float v9766 = v9763.z;
                            v9768 = v9764;
                            v9769 = v9765;
                            v9770 = v9766;
                        }
                        else
                        {
                            v9768 = 1.0f;
                            v9769 = 1.0f;
                            v9770 = 1.0f;
                        }
                        uint v9771 = asuint(v9698);
                        uint v9772 = asuint(v9702);
                        if (v9236)
                        {
                            float v9775 = abs(v9699);
                            float v9776 = abs(v9697);
                            float v9777 = abs(v9700);
                            bool v9780 = and((v9777 >= v9775), (v9777 >= v9776));
                            bool v9781 = v9776 >= v9775;
                            bool v9785 = v9700 < 0.0f;
                            bool v9786 = v9699 < 0.0f;
                            float v9788 = -v9700;
                            float v9791 = select(v9781, v9699, select(v9786, v9700, v9788));
                            float v9792 = select(v9780, select(v9785, (-v9699), v9699), v9791);
                            bool v9793 = v9697 < 0.0f;
                            float v9794 = -v9697;
                            float v9796 = select(v9781, select(v9793, v9788, v9700), v9794);
                            float v9797 = select(v9780, v9794, v9796);
                            float v9800 = 40.0f * v9204;
                            float v9804 = select(v9781, select(v9793, 3.0f, 2.0f), select(v9786, 1.0f, 0.0f));
                            float v9805 = select(v9780, select(v9785, 5.0f, 4.0f), v9804);
                            uint v9806 = min(v9235, 0x0009423eu);
                            v9808 = v9642;
                            v9809 = v9805;
                            v9810 = v9729;
                            v9811 = v9792;
                            v9812 = v9772;
                            v9813 = v9797;
                            v9814 = v9800;
                            v9815 = v9771;
                            v9816 = v9701;
                            v9817 = v9768;
                            v9818 = v9769;
                            v9819 = v9770;
                            v9820 = v9806;
                            sampleCube = true;
                        }
                        else
                        {
                            v10264 = v9642;
                            v10265 = v9772;
                            v10266 = v9771;
                            v10267 = v9701;
                            v10268 = v9768;
                            v10269 = v9769;
                            v10270 = v9770;
                            v10271 = 1.0f;
                            v10272 = 1.0f;
                            v10273 = 1.0f;
                        }
                    }
                }
                else
                {
                    uint v9450 = asuint(v9288);
                    float v9451 = mad(v8360, v8372, mad(v8361, v8374, (v8362 * v8373)));
                    uint v9459 = select((0.0f > v9209), (v9450 ^ 0x80000000u), v9450);
                    float v9464 = mad(v8371, v8372, mad(v8367, v8374, (v8369 * v8373)));
                    float v9467 = mad((-v8356), v8372, (-mad(v8355, v8374, (v8359 * v8373))));
                    precise float v9468 = rcp((v8352 + v7935)) * v9205;
                    float v9470 = select((v9205 == 0.0f), 0.0f, v9468);
                    float v9474 = saturate(mad(0.01010101f, rsqrt(v9470), -0.01010101f));
                    uint v9478 = data0.Load(min(((v8305 + 12u) + v8308), 0x7fffffc0u));
                    float4 v9481 = image8.SampleLevel(filter2, float2(mad(asfloat(v9459), 0.5f, 0.5f), sqrt(v9474)), 0.0f);
                    float v9485 = f16tof32(v9478) * v8352;
                    float v9488 = saturate(mad((-v9485), v9485, 1.0f));
                    float v9491 = ((v9488 * v9488) * v9194) * saturate(mad(v8352, v9229, v9212.z));
                    float v9492 = (v9221.z * v9470) * v9491;
                    float v9493 = v9492 * v9481.x;
                    float v9494 = v9492 * v9481.y;
                    float v9499 = abs(v9451);
                    float v9497 = abs(v9464);
                    bool v9500 = v9499 >= v9497;
                    float v9498 = abs(v9467);
                    bool v9501 = v9499 >= v9498;
                    bool v9502 = and(v9500, v9501);
                    bool v9503 = v9498 >= v9497;
                    float v9504 = select(v9503, v9467, v9464);
                    float v9505 = select(v9502, v9451, v9504);
                    float v9506 = v9505 * 2.0f;
                    float v9520 = abs(v9506);
                    float v9521 = rcp(v9520);

                    float v9560, v9561, v9562;
                    if (v9228)
                    {
                        bool v9507 = v9451 < 0.0f;
                        bool v9508 = v9464 < 0.0f;
                        float v9510 = -v9451;
                        float v9513 = select(v9503, v9464, select(v9508, v9451, v9510));
                        float v9514 = select(v9502, select(v9507, (-v9464), v9464), v9513);
                        bool v9515 = v9467 < 0.0f;
                        float v9516 = -v9467;
                        float v9518 = select(v9503, select(v9515, v9510, v9451), v9516);
                        uint v9525 = select(v9503, select(v9515, 3u, 2u), select(v9508, 1u, 0u));
                        uint v9526 = select(v9502, select(v9507, 5u, 4u), v9525);
                        precise float v9527 = v9514 * v9521;
                        precise float v9529 = select(v9502, v9516, v9518) * v9521;
                        TextureCube<float4> v9533 = ResourceDescriptorHeap[min(v9227, 0x0009423eu)];
                        float v9534 = mad((v9527 + 1.5f), 2.0f, -3.0f);
                        float v9535 = mad((v9529 + 1.5f), 2.0f, -3.0f);
                        float v9536 = -v9534;
                        float v9537 = -v9535;
                        bool v9538 = v9526 == 1u;
                        bool v9540 = v9526 == 2u;
                        bool v9541 = v9526 == 3u;
                        bool v9543 = v9526 == 4u;
                        float v9545 = select(or(v9543, or(v9541, v9540)), v9534, select(v9538, -1.0f, 1.0f));
                        bool v9546 = v9526 == 5u;
                        float v9549 = select(v9541, -1.0f, select(v9540, 1.0f, v9537));
                        float v9551 = select(v9540, v9535, select(v9538, v9534, v9536));
                        float v9553 = select(v9543, 1.0f, select(v9541, v9537, v9551));
                        float v9554 = select(v9546, -1.0f, v9553);
                        float4 v9555 = v9533.SampleLevel(filter2, float3(select(v9546, v9536, v9545), v9549, v9554), 0.0f);
                        float v9556 = v9555.x;
                        float v9557 = v9555.y;
                        float v9558 = v9555.z;
                        v9560 = v9556;
                        v9561 = v9557;
                        v9562 = v9558;
                    }
                    else
                    {
                        v9560 = 1.0f;
                        v9561 = 1.0f;
                        v9562 = 1.0f;
                    }
                    uint v9563 = asuint(v9492);
                    uint v9564 = asuint(v9494);
                    if (v9236)
                    {
                        float v9567 = abs(v9464);
                        float v9568 = abs(v9467);
                        float v9569 = abs(v9451);
                        bool v9572 = and((v9569 >= v9567), (v9569 >= v9568));
                        bool v9573 = v9568 >= v9567;
                        bool v9577 = v9451 < 0.0f;
                        bool v9578 = v9464 < 0.0f;
                        float v9580 = -v9451;
                        float v9583 = select(v9573, v9464, select(v9578, v9451, v9580));
                        float v9584 = select(v9572, select(v9577, (-v9464), v9464), v9583);
                        bool v9585 = v9467 < 0.0f;
                        float v9586 = -v9467;
                        float v9588 = select(v9573, select(v9585, v9580, v9451), v9586);
                        float v9589 = select(v9572, v9586, v9588);
                        float v9592 = 40.0f * v9204;
                        float v9596 = select(v9573, select(v9585, 3.0f, 2.0f), select(v9578, 1.0f, 0.0f));
                        float v9597 = select(v9572, select(v9577, 5.0f, 4.0f), v9596);
                        uint v9598 = min(v9235, 0x0009423eu);
                        v9808 = v8352;
                        v9809 = v9597;
                        v9810 = v9521;
                        v9811 = v9584;
                        v9812 = v9564;
                        v9813 = v9589;
                        v9814 = v9592;
                        v9815 = v9563;
                        v9816 = v9493;
                        v9817 = v9560;
                        v9818 = v9561;
                        v9819 = v9562;
                        v9820 = v9598;
                        sampleCube = true;
                    }
                    else
                    {
                        v10264 = v8352;
                        v10265 = v9564;
                        v10266 = v9563;
                        v10267 = v9493;
                        v10268 = v9560;
                        v10269 = v9561;
                        v10270 = v9562;
                        v10271 = 1.0f;
                        v10272 = 1.0f;
                        v10273 = 1.0f;
                    }
                }
                if (sampleCube)
                {
                    precise float v9821 = v9811 * v9810;
                    precise float v9823 = v9813 * v9810;
                    TextureCube<float4> v9826 = ResourceDescriptorHeap[NonUniformResourceIndex(v9820)];
                    float v9827 = mad((v9821 + 1.5f), 2.0f, -3.0f);
                    float v9828 = mad((v9823 + 1.5f), 2.0f, -3.0f);
                    float v9829 = -v9827;
                    float v9830 = -v9828;
                    uint v9831 = uint(v9809);
                    bool v9832 = v9831 == 1u;
                    bool v9834 = v9831 == 2u;
                    bool v9835 = v9831 == 3u;
                    bool v9837 = v9831 == 4u;
                    float v9839 = select(or(v9837, or(v9835, v9834)), v9827, select(v9832, -1.0f, 1.0f));
                    bool v9840 = v9831 == 5u;
                    float v9843 = select(v9835, -1.0f, select(v9834, 1.0f, v9830));
                    float v9845 = select(v9834, v9828, select(v9832, v9827, v9829));
                    float v9847 = select(v9837, 1.0f, select(v9835, v9830, v9845));
                    float v9848 = select(v9840, -1.0f, v9847);
                    float4 v9849 = v9826.SampleLevel(filter5, float3(select(v9840, v9829, v9839), v9843, v9848), v9814);
                    float v9850 = v9849.x;
                    float v9851 = v9849.y;
                    float v9852 = v9849.z;
                    v10264 = v9808;
                    v10265 = v9812;
                    v10266 = v9815;
                    v10267 = v9816;
                    v10268 = v9817;
                    v10269 = v9818;
                    v10270 = v9819;
                    v10271 = v9850;
                    v10272 = v9851;
                    v10273 = v9852;
                }
            }
            else
            {
                precise float v9261 = 0.0f - v9208;
                uint v9262 = asuint(v9226);
                float v9264 = float((v9240.x >> 24u));
                float v9266 = mad(v8362, v9208, (-v8335));
                float v9268 = mad(v8361, v9208, (-v8336));
                float v9271 = mad(v8360, v9208, (-v8337));
                float v9272 = 0.003921569f * v9264;
                float v9274 = mad(v9272, v8362, v8335);
                float v9275 = mad(v9272, v8361, v8336);
                float v9276 = mad(v9272, v8360, v8337);
                float v9284 = mad(v9276, v9276, mad(v9275, v9275, (v9274 * v9274)));
                float v9285 = mad(v9271, v9271, mad(v9268, v9268, (v9266 * v9266)));
                uint v9289 = asuint(v9288);
                uint v9292 = select((0.0f > v9209), (v9289 ^ 0x80000000u), v9289);
                float v9295 = f16tof32((v9240.y >> 16u));
                precise float v9298 = v9205 * rcp(((v9205 + v7935) + v9284));
                float v9300 = select((v9205 == 0.0f), 0.0f, v9298);
                float v9306 = saturate(mad(0.01010101f, rsqrt(v9300), -0.01010101f));
                float4 v9308 = image8.SampleLevel(filter2, float2(mad(asfloat(v9292), 0.5f, 0.5f), sqrt(v9306)), 0.0f);
                uint4 v9312 = data0.Load4(min(v8317, 0x7fffffc0u));
                uint4 v9315 = data0.Load4(min(v8324, 0x7fffffc0u));
                float v9320 = mad(-0.003921569f, v9264, v9261);
                float v9321 = max(0.0f, (v9261 - f16tof32((v9262 >> 16u))));
                float v9322 = v8362 * v8373;
                float v9325 = saturate((v9321 * f16tof32(v9262)));
                float v9330 = mad((-v8360), v8372, mad(v8361, (-v8374), (-v9322)));
                float v9334 = f16tof32(v9312.w) * v8352;
                float v9335 = (v9325 * v9325) * (f16tof32(v9240.y) - v9295);
                float v9339 = mad(saturate(v9330), f16tof32(v9315.w), f16tof32((v9315.w >> 16u)));
                float v9340 = saturate(v9339);
                float v9343 = saturate(mad((-v9334), v9334, 1.0f));
                float v9345 = -v9340;
                float v9347 = v9340 * v9340;
                float v9349 = mad(v9335, mad(v9325, -2.0f, 3.0f), v9295) * sqrt(v9285);
                float v9350 = saturate(v9349);
                float v9355 = ((v9343 * v9343) * v9194) * saturate(mad(v8352, v9229, v9212.z));
                float v9357 = mad((v9347 * v9347), mad(v9345, v9340, mad(v9345, v9340, 3.0f)), mad(v9340, v9345, v9340));
                float v9361 = mad((-(v9350 * v9350)), mad(v9350, -2.0f, 3.0f), 1.0f);
                float v9364 = (v9221.z * v9300) * (((v9355 * v9340) * v9357) * v9361);
                float v9365 = v9364 * v9308.y;
                float v9366 = v9364 * v9308.x;

                float v9405, v9406, v9407;
                if (v9228)
                {
                    float v9381 = f16tof32((v8312.z >> 16u)) * mad(v8360, v8372, mad(v8361, v8374, v9322));
                    float v9382 = mad(v8371, v8372, mad(v8367, v8374, (v8369 * v8373)));
                    float v9383 = mad(v8356, v8372, mad(v8355, v8374, (v8359 * v8373)));
                    float v9384 = rcp(v9381);
                    float v9385 = f16tof32(v8312.z);
                    float v9386 = v9385 * v9382;
                    float v9387 = v9383 * v9385;
                    precise float v9388 = v9387 * v9384;
                    precise float v9391 = v9386 * v9384;
                    float v9394 = mad(f16tof32((v9249.x >> 16u)), -0.5f, -0.0f);
                    float v9395 = mad(v9394, select((v9387 == 0.0f), 0.0f, v9388), 0.5f);
                    float v9396 = mad((f16tof32(v9249.x) * 0.5f), select((v9386 == 0.0f), 0.0f, v9391), 0.5f);
                    Texture2D<float4> v9399 = ResourceDescriptorHeap[min(v9227, 0x0009423eu)];
                    float4 v9400 = v9399.SampleLevel(filter0, float2(v9396, v9395), 0.0f);
                    float v9401 = v9400.x;
                    float v9402 = v9400.y;
                    float v9403 = v9400.z;
                    v9405 = v9401;
                    v9406 = v9402;
                    v9407 = v9403;
                }
                else
                {
                    v9405 = 1.0f;
                    v9406 = 1.0f;
                    v9407 = 1.0f;
                }
                uint v9408 = asuint(v9364);
                uint v9409 = asuint(v9365);
                if (v9236)
                {
                    float v9414 = -v9275;
                    float v9420 = -v9276;
                    float v9421 = mad(v9420, v8356, mad(v9414, v8355, (-(v9274 * v8359))));
                    float v9422 = mad(v9420, v8371, mad(v9414, v8367, (-(v9274 * v8369))));
                    float v9423 = rcp((1.0f + v9320));
                    float v9431 = saturate((f16tof32(v9223) * v9320)) * v9254;
                    float v9432 = mad((v9422 * f16tof32(v9249.y)), v9423, v9256);
                    float v9434 = mad((-(v9421 * f16tof32(v9258))), v9423, v9257);
                    Texture2D<float4> v9437 = ResourceDescriptorHeap[min(v9235, 0x0009423eu)];
                    float4 v9438 = v9437.SampleLevel(filter1, float2(v9432, v9434), v9431);
                    float v9439 = v9438.x;
                    float v9440 = v9438.y;
                    float v9441 = v9438.z;
                    v10264 = v8352;
                    v10265 = v9409;
                    v10266 = v9408;
                    v10267 = v9366;
                    v10268 = v9405;
                    v10269 = v9406;
                    v10270 = v9407;
                    v10271 = v9439;
                    v10272 = v9440;
                    v10273 = v9441;
                }
                else
                {
                    v10264 = v8352;
                    v10265 = v9409;
                    v10266 = v9408;
                    v10267 = v9366;
                    v10268 = v9405;
                    v10269 = v9406;
                    v10270 = v9407;
                    v10271 = 1.0f;
                    v10272 = 1.0f;
                    v10273 = 1.0f;
                }
            }
            float v10279 = 0.003921569f * float(((asuint(v9224) >> 9u) & 255u));
            float v10281 = mad(v10279, (-1.0f + v10271), 1.0f);
            float v10282 = mad(v10279, (-1.0f + v10272), 1.0f);
            float v10283 = mad(v10279, (-1.0f + v10273), 1.0f);
            uint v10291 = ((lightType & 511u) << 4u) + ((dispatchWords.y >> 22u) & 12u);
            float4 v10292 = asfloat(data3.Load4(v10291));
            float v10297 = v10292.x * v10292.w;
            float v10298 = v10292.y * v10292.w;
            float v10299 = v10292.z * v10292.w;

            float v10347, v10348;
            uint v10349;
            if (v9228)
            {
                uint v10303 = v9240.x & 0x00ffffffu;

                float v10324, v10325, v10326;
                if (v10303 == 0u)
                {
                    v10324 = v10268;
                    v10325 = v10269;
                    v10326 = v10270;
                }
                else
                {
                    float v10306 = 1.0f - v10269;
                    float v10313 = mad(0.003921569f, float((v10303 >> 16u)), v10306);
                    float v10315 = mad(0.003921569f, float((v9240.x & 255u)), v10306);
                    float v10317 = mad(0.003921569f, float(((v10303 >> 8u) & 255u)), v10306);
                    float v10319 = saturate(v10313) * v10268;
                    float v10320 = saturate(v10315) * v10268;
                    float v10321 = saturate(v10317) * v10268;
                    v10324 = v10320;
                    v10325 = v10321;
                    v10326 = v10319;
                }
                float v10331 = asfloat(data0.Load(min(((v9183 + 4u) + v8308), 0x7fffffc0u)));
                float v10335 = saturate(mad(f16tof32(asuint(v9215)), v10264, v10331));
                float v10342 = mad(v10335, (1.0f - v10324), v10324) * v10297;
                uint v10343 = asuint(v10342);
                float v10344 = mad(v10335, (1.0f - v10325), v10325) * v10298;
                float v10345 = mad(v10335, (1.0f - v10326), v10326) * v10299;
                v10347 = v10345;
                v10348 = v10344;
                v10349 = v10343;
            }
            else
            {
                uint v10301 = asuint(v10297);
                v10347 = v10299;
                v10348 = v10298;
                v10349 = v10301;
            }
            bool v10354 = ((lightFlags >> 18u) & 1u) == 1u;
            bool v10355 = and(v7936, v2245);
            float v10360 = min(max(0.1f, (rcp(max(0.0001f, v8372)) * v848)), v8953);
            float v10361 = select(v10355, v10360, v8953);
            bool v10362 = or(v10354, v10355);
            float v10367 = select(v10362, exp2((v7922 * v10361)), 1.0f);
            float v10369 = select(v10362, exp2((v7938 * v10361)), 1.0f);
            float v10371 = select(v10362, exp2((v7941 * v10361)), 1.0f);
            bool v10373 = select(v10354, v10355, select(v7936, v2399, true));

            float v10403;
            uint v10404, v10405;
            if (v10373)
            {
                uint v10400 = asuint(v10367);
                uint v10401 = asuint(v10369);
                v10403 = v10371;
                v10404 = v10400;
                v10405 = v10401;
            }
            else
            {
                float v10377 = max(0.0f, (select(v10354, -1.0f, 1.0f) * v8372));
                bool v10378 = select(v10354, false, v10355);

                float v10389;
                if (v10378)
                {
                    float v10383 = 1.0f - v10377;
                    float v10384 = v10383 * v10383;
                    float v10387 = mad(((v10384 * v10384) * v10383), -0.98f, 0.98f);
                    v10389 = v10387;
                }
                else
                {
                    float v10381 = (v10377 * v10377) * v10377;
                    v10389 = v10381;
                }
                precise float v10390 = v10389 * v10369;
                bool v10391 = v10389 == 0.0f;
                uint v10393 = asuint(select(v10391, 0.0f, v10390));
                precise float v10394 = v10389 * v10367;
                uint v10396 = asuint(select(v10391, 0.0f, v10394));
                precise float v10397 = v10389 * v10371;
                float v10398 = select(v10391, 0.0f, v10397);
                v10403 = v10398;
                v10404 = v10396;
                v10405 = v10393;
            }
            float v10407 = asfloat(v10404) * v10348;
            float v10410 = asfloat(v10405) * asfloat(v10349);
            precise float v10411 = v10403 * v10347;
            float v10415 = 0.003921569f * asfloat(v10265);
            uint v10416 = asuint(v10415);
            float v10417 = float(((v9218 >> 16u) & 255u));
            uint v10418 = asuint(v10417);
            float v10419 = v10410 * v10281;
            float v10420 = v10407 * v10282;
            uint v10421 = asuint(v10420);
            float v10424 = v10415 * v10417;
            float v10425 = select(v9236, v10419, v10410);
            float v10426 = select(v9236, v10420, v10407);
            uint v10427 = select(v9236, asuint((v10411 * v10283)), asuint(v10411));
            v10429 = v10410;
            v10430 = v10407;
            v10431 = v10411;
            v10432 = v10419;
            v10433 = v10421;
            v10434 = v10418;
            v10435 = v10416;
            v10436 = v10265;
            v10437 = v10349;
            v10438 = v10404;
            v10439 = v10427;
            v10440 = v10266;
            v10441 = v10267;
            v10442 = v10426;
            v10443 = v10425;
            v10444 = v10424;
        }
        else
        {
            v10429 = v8372;
            v10430 = v8953;
            v10431 = v8352;
            v10432 = v8337;
            v10433 = v8949;
            v10434 = v8950;
            v10435 = v8951;
            v10436 = v8952;
            v10437 = v8955;
            v10438 = v8954;
            v10439 = 0u;
            v10440 = 0u;
            v10441 = 0.0f;
            v10442 = 0.0f;
            v10443 = 0.0f;
            v10444 = 0.0f;
        }
    }
    else
    {
        v10429 = v8372;
        v10430 = v8953;
        v10431 = v8352;
        v10432 = v8337;
        v10433 = v8949;
        v10434 = v8950;
        v10435 = v8951;
        v10436 = v8952;
        v10437 = v8955;
        v10438 = v8954;
        v10439 = 0u;
        v10440 = 0u;
        v10441 = 0.0f;
        v10442 = 0.0f;
        v10443 = 0.0f;
        v10444 = 0.0f;
    }
    bool v10446 = 0.0f < asfloat(v10440);
    bool v10448 = and(v7917, and(v7915, v2245));
    float v10451 = v10443 * v7901;
    uint v10453 = asuint(select(v10446, v10451, v10431));
    float v10455 = asfloat(v10439) * v7901;
    uint v10457 = asuint(select(v10446, v10455, v10432));
    float v10459 = mad(select(v10448, v7947, 0.31830987f), v10441, (select(v10448, v7944, 0.0f) * v10444));
    uint v10461 = asuint(select(v10446, v10459, v10429));
    float v10462 = v10442 * v7901;
    uint v10464 = asuint(select(v10446, v10462, v10430));
    float v10465 = asfloat(v8256);
    float v10467 = select(v10446, mad(v10459, v10451, v10465), v10465);
    uint v10468 = asuint(v10467);
    float v10469 = asfloat(v8255);
    float v10471 = select(v10446, mad(v10459, v10462, v10469), v10469);
    uint v10472 = asuint(v10471);
    float v10473 = asfloat(v8254);
    float v10475 = select(v10446, mad(v10459, v10455, v10473), v10473);
    uint v10476 = asuint(v10475);
    result.v10478 = v10476;
    result.v10479 = v10472;
    result.v10480 = v10468;
    result.v10481 = v10461;
    result.v10482 = v10464;
    result.v10483 = v10453;
    result.v10484 = v10457;
    result.v10485 = v10433;
    result.v10486 = v10434;
    result.v10487 = v10435;
    result.v10488 = v10436;
    result.v10489 = v10437;
    result.v10490 = v10438;
    return result;
}

struct ScanDirectLightsResult
{
    uint v10529, v10530, v10531, v10532, v10533, v10534, v10535;
    uint v10536, v10537, v10538, v10539, v10540, v10541, v10542;
    uint v10543, v10544, v10545, v10546, v10547, v10548, v10549;
    uint v10550;
};

ScanDirectLightsResult scanDirectLights(
    uint wave, uint4 dispatchWords, uint dataBias, uint hitTag, bool inactive, bool v767, bool v768,
    float v800, float v802, float v804, float v848, bool v926, uint v1929, uint v1937, uint v1938,
    uint v1939, bool v1980, float v1984, float v1986, float v1988, bool v2245, bool v2247, bool v2399,
    uint v7493, uint v7494, uint v7495, uint v7603, uint v7604, uint v7605, uint v7606, float v7613,
    float v7617, float v7621, uint v7672, uint v7696, uint v7697, uint v7700, uint v7878, uint v7879,
    uint v7880, uint v7881, uint v7882, uint v7883, uint v7884, uint v7885, uint v7886, uint v7887,
    uint v7888, uint v7897, uint v7899, bool v7900, float v7901, bool v7902)
{
    ScanDirectLightsResult result;
    // Visit the eight light words in order, then the set bits in each word.
    bool v7915 = 16u == v1938;
    float v7916 = asfloat(v1937);
    bool v7917 = 0.0f < v7916;
    bool scanLights7919 = and(v7902, and(v7900, v2247));
    float v7922 = select(scanLights7919, (-1.442695f * v7617), asfloat(v7883));
    bool v7923 = 8190u == hitTag;
    float v7927 = select(scanLights7919, (1.0f - asfloat(v1929)), asfloat(v7881));
    float v7928 = asfloat(v7899);
    float v7931 = select(scanLights7919, (5e-05f * v7928), asfloat(v7882));
    bool v7932 = 0u != v1938;
    float v7935 = select(scanLights7919, (0.25f * v7928), asfloat(v7700));
    bool v7936 = 0.0f < v848;
    float v7938 = select(scanLights7919, (-1.442695f * v7613), v7613);
    float v7941 = select(scanLights7919, (-1.442695f * v7621), asfloat(v7884));
    float v7944 = select(scanLights7919, (0.95492953f * v7916), asfloat(v7885));
    float v7947 = select(scanLights7919, (0.31830987f * asfloat(v1939)), v7617);
    uint v7949 = 0u;
    uint v7950 = v7878;
    uint v7951 = v7879;
    uint v7952 = v7880;
    uint v7953 = v7897;
    uint v7954 = v7886;
    uint v7955 = v7887;
    uint v7956 = v7888;
    uint v7957 = v7603;
    uint v7958 = v7604;
    uint v7959 = v7605;
    uint v7960 = v7606;
    uint v7961 = v7493;
    uint v7962 = v7494;
    uint v7963 = v7495;

    uint v7986, v10501, v10502, v10503, v10504, v10505;
    uint v10506, v10507, v10508, v10509, v10510, v10511;
    uint v10512, v10513;
    [loop] while (true)
    {
        uint v7987;
        if (v7949 == 0u)
        {
            uint v7984 = select(scanLights7919, v7696, v7953);
            v7986 = v7984;
            v7987 = v7954;
        }
        else
        {
            uint v7969 = (1u << ((v7949 + 0xffffffffu) & 31u)) & v7697;

            uint v7981;
            if (and((0u != v7969), scanLights7919))
            {
                float4 v7977 = values10[min((v7949 + v7672), 0x07ffffffu)];
                uint v7979 = asuint(v7977.x);
                v7981 = v7979;
            }
            else
            {
                uint v7973 = select(scanLights7919, 0u, v7953);
                v7981 = v7973;
            }
            uint v7982 = select(scanLights7919, v7969, v7954);
            v7986 = v7981;
            v7987 = v7982;
        }
        uint union8246 = combinedMask(wave, 20u, v7949, select(scanLights7919, v7986, 0u));
        if (union8246 == 0u)
        {
            v10501 = v7950;
            v10502 = v7951;
            v10503 = v7952;
            v10504 = v7987;
            v10505 = v7955;
            v10506 = v7956;
            v10507 = v7957;
            v10508 = v7958;
            v10509 = v7959;
            v10510 = v7960;
            v10511 = v7961;
            v10512 = v7962;
            v10513 = v7963;
        }
        else
        {
            uint v8249 = select(scanLights7919, union8246, v7987);
            uint v8251 = (v7949 << 5u) + 0xfffffff8u;
            uint v8253 = 0u;
            uint v8254 = v7950;
            uint v8255 = v7951;
            uint v8256 = v7952;
            uint v8257 = v8249;
            uint v8258 = v7955;
            uint v8259 = v7956;
            uint v8260 = v7957;
            uint v8261 = v7958;
            uint v8262 = v7959;
            uint v8263 = v7960;
            uint v8264 = v7961;
            uint v8265 = v7962;
            uint v8266 = v7963;
            uint remaining8252 = union8246;

            uint v10478, v10479, v10480, v10481, v10482, v10483;
            uint v10484, v10485, v10486, v10487, v10488, v10489;
            uint v10490;
            [loop] while (true)
            {
                uint v8295 = uint(firstbitlow(remaining8252));
                uint v8297 = 1u << (v8295 & 31u);
                uint v8298 = v8297 & v7986;
                if (and((0u != v8298), scanLights7919))
                {
                    ShadeMaskedLightResult shadeMaskedLightResult = shadeMaskedLight(
                        dispatchWords, dataBias, hitTag, inactive, v767, v768, v800, v802, v804, v848, v926, v1929,
                        v1980, v1984, v1986, v1988, v2245, v2399, v7901, v7915, v7917, v7922, v7923, v7927, v7931,
                        v7932, v7935, v7936, v7938, v7941, v7944, v7947, v8251, v8254, v8255, v8256, v8295);
                    v10478 = shadeMaskedLightResult.v10478;
                    v10479 = shadeMaskedLightResult.v10479;
                    v10480 = shadeMaskedLightResult.v10480;
                    v10481 = shadeMaskedLightResult.v10481;
                    v10482 = shadeMaskedLightResult.v10482;
                    v10483 = shadeMaskedLightResult.v10483;
                    v10484 = shadeMaskedLightResult.v10484;
                    v10485 = shadeMaskedLightResult.v10485;
                    v10486 = shadeMaskedLightResult.v10486;
                    v10487 = shadeMaskedLightResult.v10487;
                    v10488 = shadeMaskedLightResult.v10488;
                    v10489 = shadeMaskedLightResult.v10489;
                    v10490 = shadeMaskedLightResult.v10490;
                }
                else
                {
                    uint v8302 = select(scanLights7919, v8298, v8257);
                    v10478 = v8254;
                    v10479 = v8255;
                    v10480 = v8256;
                    v10481 = v8302;
                    v10482 = v8258;
                    v10483 = v8259;
                    v10484 = v8260;
                    v10485 = v8261;
                    v10486 = v8262;
                    v10487 = v8263;
                    v10488 = v8264;
                    v10489 = v8265;
                    v10490 = v8266;
                }
                uint v10492 = v8253 + 1u;
                bool v10494 = or((remaining8252 == v8297), (v10492 >= 4096u));
                if (v10494) break;
                uint v10496 = v8297 ^ remaining8252;
                uint v10497 = select(scanLights7919, v10496, v10481);
                v8253 = v10492;
                v8254 = v10478;
                v8255 = v10479;
                v8256 = v10480;
                v8257 = v10497;
                v8258 = v10482;
                v8259 = v10483;
                v8260 = v10484;
                v8261 = v10485;
                v8262 = v10486;
                v8263 = v10487;
                v8264 = v10488;
                v8265 = v10489;
                v8266 = v10490;
                remaining8252 = v10496;
            }
            v10501 = v10478;
            v10502 = v10479;
            v10503 = v10480;
            v10504 = v10481;
            v10505 = v10482;
            v10506 = v10483;
            v10507 = v10484;
            v10508 = v10485;
            v10509 = v10486;
            v10510 = v10487;
            v10511 = v10488;
            v10512 = v10489;
            v10513 = v10490;
        }
        uint v10514 = v7949 + 1u;
        if (v10514 == 8u) break;
        v7949 = v10514;
        v7950 = v10501;
        v7951 = v10502;
        v7952 = v10503;
        v7953 = v7986;
        v7954 = v10504;
        v7955 = v10505;
        v7956 = v10506;
        v7957 = v10507;
        v7958 = v10508;
        v7959 = v10509;
        v7960 = v10510;
        v7961 = v10511;
        v7962 = v10512;
        v7963 = v10513;
    }
    uint v10517 = asuint(v7922);
    uint v10518 = asuint(v7927);
    uint v10519 = asuint(v7931);
    uint v10520 = asuint(v7935);
    uint v10521 = asuint(v7938);
    uint v10522 = asuint(v7941);
    uint v10523 = asuint(v7944);
    uint v10524 = asuint(v7947);
    result.v10529 = v10501;
    result.v10530 = v10502;
    result.v10531 = v10503;
    result.v10532 = v10518;
    result.v10533 = v10519;
    result.v10534 = v10520;
    result.v10535 = v10521;
    result.v10536 = v10517;
    result.v10537 = v10522;
    result.v10538 = v10523;
    result.v10539 = v10524;
    result.v10540 = v7986;
    result.v10541 = v10504;
    result.v10542 = v10505;
    result.v10543 = v10506;
    result.v10544 = v10507;
    result.v10545 = v10508;
    result.v10546 = v10509;
    result.v10547 = v10510;
    result.v10548 = v10511;
    result.v10549 = v10512;
    result.v10550 = v10513;
    return result;
}

struct SampleMaterialLayersResult
{
    uint v11094, v11095, v11096, v11097, v11098, v11099, v11100;
    float v11101, v11102;
    uint v11103, v11104, v11105, v11106, v11107, v11108, v11109;
    uint v11110, v11111, v11112, v11113, v11114, v11115, v11116;
    uint v11117, v11118, v11119, v11120, v11121, v11122, v11123;
    uint v11124, v11125, v11126;
};

SampleMaterialLayersResult sampleMaterialLayers(
    uint4 dispatchWords, float4 v179, float v800, float v802, float v804, float v811, uint v1935,
    uint v1936, uint v1937, uint v1938, uint v1939, float v1984, float v1986, float v1988, float v7312,
    uint v7899, uint v10529, uint v10530, uint v10531, uint v10532, uint v10533, uint v10534, uint v10535,
    uint v10536, uint v10537, uint v10538, uint v10539, uint v10540, uint v10541, uint v10542,
    uint v10543, uint v10544, uint v10545, uint v10546, uint v10547, float v10555, uint v10556,
    float v10560, uint v10561, float v10564)
{
    SampleMaterialLayersResult result;
    float v10587 = mad(-16.0f, float(int(uint(int((-0.0625f * v179.x))))), ((-8.0f + v802) - v179.x));
    float v10588 = mad(-16.0f, float(int(uint(int((-0.0625f * v179.y))))), ((-8.0f + v804) - v179.y));
    uint v10598 = 15u + uint(int(ceil((0.0625f * v10587))));
    uint v10599 = 15u + uint(int(ceil((0.0625f * v10588))));
    uint v10600 = 1u + uint(int(ceil((0.0625f * v811))));
    uint v10602 = (v10599 | v10598) | v10600;
    if ((-1) >= int(v10602))
    {
        result.v11094 = v1935;
        result.v11095 = v1936;
        result.v11096 = v1937;
        result.v11097 = v1938;
        result.v11098 = v1939;
        result.v11099 = v7899;
        result.v11100 = v10598;
        result.v11101 = v7312;
        result.v11102 = v10564;
        result.v11103 = v10561;
        result.v11104 = v10556;
        result.v11105 = v10599;
        result.v11106 = v10600;
        result.v11107 = v10602;
        result.v11108 = v10529;
        result.v11109 = v10530;
        result.v11110 = v10531;
        result.v11111 = v10532;
        result.v11112 = v10533;
        result.v11113 = v10534;
        result.v11114 = v10535;
        result.v11115 = v10536;
        result.v11116 = v10537;
        result.v11117 = v10538;
        result.v11118 = v10539;
        result.v11119 = v10540;
        result.v11120 = v10541;
        result.v11121 = v10542;
        result.v11122 = v10543;
        result.v11123 = v10544;
        result.v11124 = v10545;
        result.v11125 = v10546;
        result.v11126 = v10547;
    }
    else
    {
        bool v10608 = and((30 > int(v10599)), (30 > int(v10598)));
        if (and((15 > int(v10600)), v10608))
        {
            uint v10615 = ((v10599 * 30u) + v10598) + (900u * v10600);
            uint v10616 = v10615 * 20u;
            uint v10619 = (dispatchWords.y >> 16u) & 12u;
            uint v10620 = 0x7fffffc0u - v10619;
            uint v10623 = data6.Load((min((v10616 + 16u), v10620) + v10619));

            uint v10762, v10763, v10764, v10765, v10766, v10767;
            uint v10768, v10769, v10770, v10771, v10772, v10773;
            uint v10774, v10775, v10776, v10777, v10778, v10779;
            uint v10780, v10781, v10782;
            if (0u == v10623)
            {
                v10762 = 0xffffffffu;
                v10763 = 0u;
                v10764 = v10529;
                v10765 = v10530;
                v10766 = v10531;
                v10767 = v10532;
                v10768 = v10533;
                v10769 = v10534;
                v10770 = v10535;
                v10771 = v10536;
                v10772 = v10537;
                v10773 = v10538;
                v10774 = v10539;
                v10775 = v10540;
                v10776 = v10541;
                v10777 = v10542;
                v10778 = v10543;
                v10779 = v10544;
                v10780 = v10545;
                v10781 = v10546;
                v10782 = v10547;
            }
            else
            {
                uint v10628 = 0u;
                uint v10629 = 0u;
                uint v10630 = 0xffffffffu;
                uint v10631 = 0u;
                float v10632 = 0.0f;

                uint v10642;
                float4 v10665;
                float v10671, v10672, v10673, v10682, v10685, v10686;
                float v10700, v10703, v10709, v10712, v10713, v10717;
                float v10726;
                uint v10732;
                float v10733, v10735;
                uint v10736, v10737;
                [loop] while (true)
                {
                    uint v10636 = min((v10616 + ((v10629 << 1u) & 0xfffffffcu)), v10620);
                    v10642 = (data6.Load((v10636 + v10619)) >> ((v10629 << 4u) & 16u)) & 2047u;
                    uint v10643 = v10642 * 92u;
                    uint v10645 = (dispatchWords.y >> 18u) & 12u;
                    float4 v10647 = asfloat(data5.Load4((v10643 + v10645)));
                    float3 v10653 = asfloat(data5.Load3(((v10643 + 16u) + v10645)));
                    float4 v10660 = asfloat(data5.Load4(((v10643 + 44u) + v10645)));
                    v10665 = asfloat(data5.Load4(((v10643 + 64u) + v10645)));
                    v10671 = v10647.y - v804;
                    v10672 = v10647.x - v802;
                    v10673 = v10647.z - v800;
                    v10682 = mad(v10673, v10673, mad(v10672, v10672, (v10671 * v10671)));
                    float v10684 = rsqrt(max(v10682, 1.1754944e-38f));
                    v10685 = v10671 * v10684;
                    v10686 = v10672 * v10684;
                    float v10691 = mad(v10653.x, (-v10686), (-(v10653.y * v10685)));
                    float v10692 = abs(v10647.w);
                    float v10696 = saturate(mad((-v10653.z), (v10673 * v10684), v10691));
                    v10700 = saturate(((v10696 - v10660.x) * v10660.z));
                    precise float v10701 = rcp((v10692 * v10692)) * v10682;
                    v10703 = select((v10682 == 0.0f), 0.0f, v10701);
                    float v10704 = -v10700;
                    float v10706 = v10700 * v10700;
                    float v10708 = mad(v10704, v10700, mad(v10704, v10700, 3.0f));
                    v10709 = v10706 * v10706;
                    v10712 = saturate(mad((-v10703), v10703, 1.0f));
                    v10713 = mad(v10709, v10708, mad(v10700, v10704, v10700));
                    bool v10714 = or((abs(v10665.y) > 0.0f), (abs(v10665.x) > 0.0f));
                    bool v10715 = or((abs(v10665.z) > 0.0f), v10714);
                    float v10716 = v10665.y * v10671;
                    v10717 = select(v10715, v10716, v10665.y);
                    float v10722 = mad((-v10665.z), v10673, mad(v10665.x, (-v10672), (-v10716)));
                    float v10724 = saturate((v10722 + v10665.w));
                    v10726 = select(v10715, (v10724 * v10724), 1.0f);
                    uint v10728 = v10629 + 1u;
                    float v10731 = (((v10712 * v10712) * v10700) * v10713) * v10726;
                    v10732 = asuint(v10731);
                    v10733 = v10731 * v10660.w;
                    bool v10734 = v10733 > v10632;
                    v10735 = max(v10733, v10632);
                    v10736 = select(v10734, v10732, v10631);
                    v10737 = select(v10734, v10642, v10630);
                    uint v10739 = v10628 + 1u;
                    if (or((v10728 == v10623), (v10739 >= 4096u))) break;
                    v10628 = v10739;
                    v10629 = v10728;
                    v10630 = v10737;
                    v10631 = v10736;
                    v10632 = v10735;
                }
                uint v10743 = asuint(v10665.z);
                uint v10744 = asuint(v10665.w);
                uint v10745 = asuint(v10671);
                uint v10746 = asuint(v10672);
                uint v10747 = asuint(v10673);
                uint v10748 = asuint(v10682);
                uint v10749 = asuint(v10685);
                uint v10750 = asuint(v10686);
                uint v10751 = asuint(v10700);
                uint v10752 = asuint(v10703);
                uint v10753 = asuint(v10709);
                uint v10754 = asuint(v10712);
                uint v10755 = asuint(v10713);
                uint v10756 = asuint(v10717);
                uint v10757 = asuint(v10726);
                uint v10758 = asuint(v10733);
                uint v10759 = asuint(v10735);
                v10762 = v10737;
                v10763 = v10736;
                v10764 = v10759;
                v10765 = v10642;
                v10766 = v10758;
                v10767 = v10732;
                v10768 = v10756;
                v10769 = v10743;
                v10770 = v10744;
                v10771 = v10746;
                v10772 = v10745;
                v10773 = v10747;
                v10774 = v10751;
                v10775 = v10755;
                v10776 = v10754;
                v10777 = v10757;
                v10778 = v10752;
                v10779 = v10753;
                v10780 = v10748;
                v10781 = v10749;
                v10782 = v10750;
            }
            if (0xffffffffu == v10762)
            {
                result.v11094 = v1935;
                result.v11095 = v1936;
                result.v11096 = v1937;
                result.v11097 = v1938;
                result.v11098 = v1939;
                result.v11099 = v7899;
                result.v11100 = v10762;
                result.v11101 = v7312;
                result.v11102 = v10564;
                result.v11103 = v10561;
                result.v11104 = v10556;
                result.v11105 = v10763;
                result.v11106 = v10615;
                result.v11107 = v10623;
                result.v11108 = v10764;
                result.v11109 = v10765;
                result.v11110 = v10766;
                result.v11111 = v10767;
                result.v11112 = v10768;
                result.v11113 = v10769;
                result.v11114 = v10770;
                result.v11115 = v10771;
                result.v11116 = v10772;
                result.v11117 = v10773;
                result.v11118 = v10774;
                result.v11119 = v10775;
                result.v11120 = v10776;
                result.v11121 = v10777;
                result.v11122 = v10778;
                result.v11123 = v10779;
                result.v11124 = v10780;
                result.v11125 = v10781;
                result.v11126 = v10782;
            }
            else
            {
                uint v10785 = v10762 * 92u;
                uint v10788 = (dispatchWords.y >> 18u) & 12u;
                uint v10789 = 0x7fffffc0u - v10788;
                float2 v10792 = asfloat(data5.Load2((min((v10785 + 84u), v10789) + v10788)));
                uint v10794 = asuint(v10792.x);
                uint v10796 = asuint(v10792.y);
                float v10797 = asfloat(v10763);

                uint v11057, v11058, v11059, v11060, v11061, v11062;
                uint v11063;
                float v11064;
                uint v11065, v11066, v11067, v11068, v11069, v11070;
                uint v11071, v11072, v11073, v11074, v11075, v11076;
                uint v11077, v11078, v11079, v11080, v11081;
                if (or((0.0f < v10797), (0.0f > v10797)))
                {
                    float3 v10805 = asfloat(data5.Load3((min(v10785, v10789) + v10788)));
                    uint v10812 = data5.Load((min((v10785 + 28u), v10789) + v10788));
                    float v10817 = asfloat(data5.Load((min((v10785 + 56u), v10789) + v10788)));
                    uint v10822 = data5.Load((min((v10785 + 80u), v10789) + v10788));
                    float v10824 = v10805.y - v804;
                    float v10825 = v10805.x - v802;
                    float v10826 = v10805.z - v800;
                    float v10827 = asfloat(v7899);
                    float v10830 = max(1e-05f, min(5.0f, v10827));
                    float v10832 = v10830 * v10830;
                    float v10833 = mad(v10826, v10826, mad(v10825, v10825, (v10824 * v10824)));
                    float v10836 = rsqrt(max(v10833, 1.1754944e-38f));
                    float v10839 = v10836 * v10824;
                    float v10840 = v10836 * v10825;
                    float v10841 = v10836 * v10826;
                    precise float v10844 = v10832 * rcp(mad(v10830, v10830, (v10833 + v10827)));
                    float v10845 = mad(v1988, v10841, mad(v1986, v10840, (v1984 * v10839)));
                    uint v10850 = asuint(sqrt(abs(v10845)));
                    float v10851 = mad(rsqrt(v10844), 0.01010101f, -0.01010101f);
                    uint v10854 = select((0.0f > v10845), (v10850 ^ 0x80000000u), v10850);
                    float v10859 = mad(asfloat(v10854), 0.5f, 0.5f);
                    float4 v10860 = image8.SampleLevel(filter2, float2(v10859, sqrt(saturate(v10851))), 0.0f);
                    float v10866 = 0.003921569f * float(((v10822 >> 8u) & 255u));
                    precise float v10867 = rcp(v10832) * v10797;
                    float v10870 = v10867 * v10844;
                    float v10871 = v10817 * v7312;
                    float v10872 = 0.003921569f * float(((v10822 >> 16u) & 255u));
                    float v10873 = 0.003921569f * float((v10822 & 255u));
                    float v10874 = v10870 * v10860.y;
                    float v10875 = v10870 * v10860.x;
                    uint v10876 = v10812 & 255u;

                    uint v10966, v10967;
                    float v10968;
                    uint v10969, v10970, v10971, v10972, v10973, v10974;
                    uint v10975, v10976, v10977, v10978, v10979, v10980;
                    if (v10876 == 255u)
                    {
                        uint v10956 = asuint(v10817);
                        uint v10957 = asuint(v10832);
                        uint v10958 = asuint(v10840);
                        uint v10959 = asuint(v10841);
                        uint v10960 = asuint(v10860.x);
                        uint v10961 = asuint(v10860.y);
                        uint v10962 = asuint(v10866);
                        uint v10963 = asuint(v10870);
                        uint v10964 = asuint(v10872);
                        v10966 = v10964;
                        v10967 = v10962;
                        v10968 = v10873;
                        v10969 = v10958;
                        v10970 = v10959;
                        v10971 = v10960;
                        v10972 = v10961;
                        v10973 = v10956;
                        v10974 = v10963;
                        v10975 = v10957;
                        v10976 = v10774;
                        v10977 = v10775;
                        v10978 = v10776;
                        v10979 = v10777;
                        v10980 = v10778;
                    }
                    else
                    {
                        float3 v10883 = asfloat(data5.Load3((min((v10785 + 16u), v10789) + v10788)));
                        uint v10885 = asuint(v10883.x);
                        uint v10887 = asuint(v10883.y);
                        uint v10889 = asuint(v10883.z);
                        float3 v10893 = asfloat(data5.Load3((min((v10785 + 32u), v10789) + v10788)));
                        uint v10895 = asuint(v10893.x);
                        uint v10898 = asuint(v10893.z);
                        float v10902 = asfloat(data5.Load((min((v10785 + 44u), v10789) + v10788)));
                        uint v10904 = asuint(v10902);
                        float v10908 = asfloat(data5.Load((min((v10785 + 48u), v10789) + v10788)));
                        float v10914 = mad(v10893.x, v10883.z, (-(v10893.z * v10883.x)));
                        float v10916 = mad(v10893.y, v10883.x, (-(v10893.x * v10883.y)));
                        uint v10917 = asuint(v10916);
                        float v10920 = mad(v10893.z, v10883.y, (-(v10893.y * v10883.z)));
                        uint v10921 = asuint(v10920);
                        float v10927 = mad(v10893.z, v10841, mad(v10893.x, v10840, (v10893.y * v10839)));
                        uint v10928 = asuint(v10927);
                        float v10929 = mad(v10916, v10841, mad(v10920, v10840, (v10914 * v10839)));
                        uint v10930 = asuint(v10929);
                        float v10931 = mad(v10883.z, v10841, mad(v10883.x, v10840, (v10883.y * v10839)));
                        float v10932 = v10902 * v10927;
                        float v10933 = v10929 * v10902;
                        float v10935 = rcp((v10931 * v10908));
                        precise float v10936 = v10933 * v10935;
                        precise float v10939 = v10932 * v10935;
                        float v10942 = mad(select((v10933 == 0.0f), 0.0f, v10936), 0.5f, 0.5f);
                        float v10943 = mad(select((v10932 == 0.0f), 0.0f, v10939), -0.5f, 0.5f);
                        float4 v10944 = layers46.SampleLevel(filter2, float3(v10942, v10943, float(v10876)), 0.0f);
                        uint v10947 = asuint(v10944.y);
                        uint v10949 = asuint(v10944.z);
                        float v10950 = v10944.x * v10873;
                        uint v10952 = asuint((v10944.y * v10866));
                        uint v10954 = asuint((v10944.z * v10872));
                        v10966 = v10954;
                        v10967 = v10952;
                        v10968 = v10950;
                        v10969 = v10947;
                        v10970 = v10949;
                        v10971 = v10885;
                        v10972 = v10887;
                        v10973 = v10889;
                        v10974 = v10895;
                        v10975 = v10928;
                        v10976 = v10898;
                        v10977 = v10904;
                        v10978 = v10921;
                        v10979 = v10930;
                        v10980 = v10917;
                    }
                    uint v10981 = v10794 | v10796;

                    uint v11022, v11023, v11024, v11025;
                    float v11026;
                    uint v11027, v11028;
                    if (0u == v10981)
                    {
                        v11022 = v10966;
                        v11023 = v10967;
                        v11024 = v10981;
                        v11025 = v10794;
                        v11026 = v10968;
                        v11027 = v10969;
                        v11028 = v10970;
                    }
                    else
                    {
                        uint v10984 = QuadReadLaneAt(v10794, 0u);
                        uint v10985 = QuadReadLaneAt(v10794, 1u);
                        uint v10986 = QuadReadLaneAt(v10794, 2u);
                        uint v10987 = QuadReadLaneAt(v10796, 0u);
                        uint v10988 = QuadReadLaneAt(v10796, 1u);
                        uint v10989 = QuadReadLaneAt(v10796, 2u);
                        float v10990 = asfloat(v10984);
                        float v10991 = asfloat(v10987);
                        float v10996 = asfloat(v10985) - v10990;
                        float v10997 = asfloat(v10986) - v10990;
                        float v10998 = asfloat(v10988) - v10991;
                        float v10999 = asfloat(v10989) - v10991;
                        float4 v11000 = image42.SampleGrad(filter6, float2(v10792.x, v10792.y), float2(v10996, v10998), float2(v10997, v10999));
                        uint v11003 = asuint(v11000.y);
                        uint v11005 = asuint(v11000.z);
                        float4 v11006 = image37.SampleGrad(filter6, float2(v10792.x, v10792.y), float2(v10996, v10998), float2(v10997, v10999));
                        uint v11008 = asuint(v11006.x);
                        float v11009 = v11000.x * v10968;
                        uint v11010 = asuint(v11009);
                        float v11015 = v11009 * v11006.x;
                        uint v11017 = asuint(((v11000.y * asfloat(v10967)) * v11006.x));
                        uint v11019 = asuint(((v11000.z * asfloat(v10966)) * v11006.x));
                        v11022 = v11019;
                        v11023 = v11017;
                        v11024 = v11008;
                        v11025 = v11010;
                        v11026 = v11015;
                        v11027 = v11003;
                        v11028 = v11005;
                    }
                    uint v11029 = asuint(v10874);
                    float v11031 = asfloat(v1937);
                    float v11036 = v11026 * v10871;
                    uint v11037 = asuint(v11036);
                    bool v11038 = and((0.0f < v11031), (16u == v1938));
                    float v11040 = select(v11038, (0.95492953f * v11031), 0.0f) * v10874;
                    float v11041 = select(v11038, (0.31830987f * asfloat(v1939)), 0.31830987f);
                    float v11042 = mad(v11041, v10875, v11040);
                    uint v11043 = asuint(v11042);
                    float v11045 = asfloat(v11023) * v10871;
                    uint v11046 = asuint(v11045);
                    float v11048 = asfloat(v11022) * v10871;
                    uint v11049 = asuint(v11048);
                    uint v11051 = asuint((v11036 * v11042));
                    uint v11053 = asuint((v11045 * v11042));
                    uint v11055 = asuint((v11048 * v11042));
                    v11057 = v11049;
                    v11058 = v11022;
                    v11059 = v11043;
                    v11060 = v11046;
                    v11061 = v11037;
                    v11062 = v11023;
                    v11063 = v11024;
                    v11064 = v10875;
                    v11065 = v11029;
                    v11066 = v11025;
                    v11067 = v11055;
                    v11068 = v11053;
                    v11069 = v11051;
                    v11070 = v11027;
                    v11071 = v11028;
                    v11072 = v10971;
                    v11073 = v10972;
                    v11074 = v10973;
                    v11075 = v10974;
                    v11076 = v10975;
                    v11077 = v10976;
                    v11078 = v10977;
                    v11079 = v10978;
                    v11080 = v10979;
                    v11081 = v10980;
                }
                else
                {
                    v11057 = v1935;
                    v11058 = v1936;
                    v11059 = v1937;
                    v11060 = v1938;
                    v11061 = v1939;
                    v11062 = v7899;
                    v11063 = v10762;
                    v11064 = v7312;
                    v11065 = v10763;
                    v11066 = v10794;
                    v11067 = 0u;
                    v11068 = 0u;
                    v11069 = 0u;
                    v11070 = v10767;
                    v11071 = v10768;
                    v11072 = v10769;
                    v11073 = v10770;
                    v11074 = v10771;
                    v11075 = v10772;
                    v11076 = v10773;
                    v11077 = v10774;
                    v11078 = v10775;
                    v11079 = v10776;
                    v11080 = v10777;
                    v11081 = v10778;
                }
                uint v11084 = asuint((asfloat(v11069) + v10555));
                uint v11087 = asuint((asfloat(v11068) + v10560));
                float v11089 = asfloat(v11067) + v10564;
                result.v11094 = v11057;
                result.v11095 = v11058;
                result.v11096 = v11059;
                result.v11097 = v11060;
                result.v11098 = v11061;
                result.v11099 = v11062;
                result.v11100 = v11063;
                result.v11101 = v11064;
                result.v11102 = v11089;
                result.v11103 = v11087;
                result.v11104 = v11084;
                result.v11105 = v11065;
                result.v11106 = v11066;
                result.v11107 = v10796;
                result.v11108 = v11067;
                result.v11109 = v11068;
                result.v11110 = v11069;
                result.v11111 = v11070;
                result.v11112 = v11071;
                result.v11113 = v11072;
                result.v11114 = v11073;
                result.v11115 = v11074;
                result.v11116 = v11075;
                result.v11117 = v11076;
                result.v11118 = v11077;
                result.v11119 = v11078;
                result.v11120 = v11079;
                result.v11121 = v11080;
                result.v11122 = v11081;
                result.v11123 = v10779;
                result.v11124 = v10780;
                result.v11125 = v10781;
                result.v11126 = v10782;
            }
        }
        else
        {
            result.v11094 = v1935;
            result.v11095 = v1936;
            result.v11096 = v1937;
            result.v11097 = v1938;
            result.v11098 = v1939;
            result.v11099 = v7899;
            result.v11100 = v10598;
            result.v11101 = v7312;
            result.v11102 = v10564;
            result.v11103 = v10561;
            result.v11104 = v10556;
            result.v11105 = v10599;
            result.v11106 = v10600;
            result.v11107 = v10602;
            result.v11108 = v10529;
            result.v11109 = v10530;
            result.v11110 = v10531;
            result.v11111 = v10532;
            result.v11112 = v10533;
            result.v11113 = v10534;
            result.v11114 = v10535;
            result.v11115 = v10536;
            result.v11116 = v10537;
            result.v11117 = v10538;
            result.v11118 = v10539;
            result.v11119 = v10540;
            result.v11120 = v10541;
            result.v11121 = v10542;
            result.v11122 = v10543;
            result.v11123 = v10544;
            result.v11124 = v10545;
            result.v11125 = v10546;
            result.v11126 = v10547;
        }
    }
    return result;
}

struct ShadeDirectHitsResult
{
    uint v11130, v11131, v11132, v11133, v11134, v11135, v11136;
    float v11137, v11138;
    uint v11139, v11140, v11141, v11142, v11143, v11144, v11145;
    uint v11146, v11147, v11148, v11149, v11150, v11151, v11152;
    uint v11153, v11154, v11155, v11156, v11157, v11158, v11159;
    uint v11160, v11161, v11162, v11163, v11164, v11165;
};

ShadeDirectHitsResult shadeDirectHits(
    uint wave, uint4 dispatchWords, uint dataBias, float4 v179, float4 v183, bool needsUpdate,
    uint hitTag, float hitDistance, bool inactive, uint lightingFlags, bool v767, bool v768, bool v769,
    uint v774, float v800, float v802, float v804, float v811, float v815, float v824, float v848,
    bool v926, bool v945, uint v1929, uint v1934, uint v1935, uint v1936, uint v1937, uint v1938,
    uint v1939, uint v1940, uint v1941, float v1942, bool v1969, bool v1980, float v1984, float v1986,
    float v1988, bool v2245, bool v2247, bool v2398, bool v2399, float v4332, float hitRadius,
    float v6544, uint v6545, uint v6547, uint v6550, uint v6551, uint v6552, uint v6553, uint v6554,
    uint v6555, uint v6556, uint v6557, uint v6558, uint v6559, uint v6560, uint v6561, uint v6562,
    uint v6563, uint v6564, uint v6565, uint v6566, uint v6567, uint v6568, uint v6569, uint v6570,
    uint v6571, uint v6572, uint v6573, uint v6574, uint v6575, uint lightGridSize)
{
    ShadeDirectHitsResult result;
    // Project the shadow taps and evaluate visibility.
    float3 v6580 = asfloat(probeData.Load3((1756u + dataBias)));
    float3 v6585 = asfloat(probeData.Load3((1784u + dataBias)));
    float v6587 = v6585.y;
    float v6591 = select(v2247, (v802 - v6580.x), asfloat(v6553));
    uint v6592 = asuint(v6591);
    float v6595 = select(v2247, (v804 - v6580.y), asfloat(v6552));
    uint v6596 = asuint(v6595);
    float v6599 = select(v2247, (v800 - v6580.z), asfloat(v6551));
    uint v6600 = asuint(v6599);
    float v6606 = asfloat(select(v2247, (0x7fffffffu & v6592), v6550));
    float v6608 = asfloat(select(v2247, (0x7fffffffu & v6600), v6555));
    float v6610 = max(max(v6606, asfloat((0x7fffffffu & v6596))), v6608);
    uint v6614 = uint(log2((v6585.z * v6610)));
    uint v6615 = select(v2247, v6614, v6554);
    float v6618 = float((1u << (v6614 & 31u)));
    float v6619 = select(v2247, v6618, v6606);
    float v6621 = select(v2247, ((0.03125f * v6585.x) * v6618), v6608);
    float inv6621 = rcp(v6621);
    bool v6624 = select(and((6u > v6615), v1969), v2399, true);

    uint v6660, v6661, v6662, v6663, v6664;
    if (v6624)
    {
        uint v6657 = select(v2247, 0xffffffffu, v6574);
        uint v6658 = asuint(v6619);
        v6660 = v6658;
        v6661 = v6572;
        v6662 = v6657;
        v6663 = v6573;
        v6664 = v6556;
    }
    else
    {
        precise float v6627 = v6591 * inv6621;
        precise float v6630 = v6595 * inv6621;
        precise float v6633 = v6599 * inv6621;
        float v6636 = mad(select((v6591 == 0.0f), 0.0f, v6627), 0.5f, 0.5f);
        float v6637 = mad(select((v6595 == 0.0f), 0.0f, v6630), 0.5f, 0.5f);
        uint v6638 = asuint(v6637);
        float v6639 = mad(select((v6599 == 0.0f), 0.0f, v6633), 0.5f, 0.5f);
        float v6643 = float(int(lightGridSize));
        uint v6648 = uint((v6643 * v6639));
        uint v6649 = (lightGridSize * v6615) + uint((v6643 * v6636));
        uint v6652 = uint((v6643 * v6637));
        uint v6654 = ((v6649 * lightGridSize) + v6652) * lightGridSize;
        uint v6655 = v6654 + v6648;
        v6660 = v6648;
        v6661 = v6654;
        v6662 = v6655;
        v6663 = v6652;
        v6664 = v6638;
    }
    bool v6667 = select(and((0xffffffffu != v6662), v1969), v2399, true);

    uint v6687, v6688;
    if (v6667)
    {
        uint v6684 = select(v2247, 1u, v6660);
        uint v6685 = select(v2247, 0u, v6661);
        v6687 = v6684;
        v6688 = v6685;
    }
    else
    {
        float4 v6671 = values10[min((v6662 << 3u), 0x07ffffffu)];
        uint v6673 = asuint(v6671.x);
        bool v6678 = select((1u == ((v6673 >> 7u) & 1u)), false, v769);
        uint v6679 = select(v6678, 0u, 1u);
        bool v6681 = and((0u != (0xffffff7fu & v6673)), select(v926, v1980, true));
        uint v6682 = select(v6681, 1u, 0u);
        v6687 = v6679;
        v6688 = v6682;
    }
    bool v6689 = 0u != v6687;
    bool v6691 = select(and(v6689, v1969), v2399, true);

    uint v7292, v7293, v7294, v7295, v7296, v7297;
    uint v7298, v7299, v7300, v7301, v7302, v7303;
    uint v7304, v7305, v7306, v7307, v7308, v7309;
    uint v7310;
    if (v6691)
    {
        uint v7287 = select(v2247, 0x3f800000u, v6558);
        uint v7288 = select(v2247, 0x3f800000u, v6557);
        uint v7289 = select(v2247, 0x3f800000u, v6664);
        uint v7290 = select(v2247, 0x3f800000u, v6662);
        v7292 = v7290;
        v7293 = v6663;
        v7294 = v6575;
        v7295 = v7289;
        v7296 = v7288;
        v7297 = v7287;
        v7298 = v6559;
        v7299 = v6560;
        v7300 = v6561;
        v7301 = v6562;
        v7302 = v6563;
        v7303 = v6564;
        v7304 = v6565;
        v7305 = v6566;
        v7306 = v6567;
        v7307 = v6568;
        v7308 = v6569;
        v7309 = v6570;
        v7310 = v6571;
    }
    else
    {
        ProjectShadowResult projectShadowResult = projectShadow(
            dispatchWords, dataBias, v183, hitTag, lightingFlags, v767, v769, v774, v800, v802, v804,
            v926, v1929, v1934, v1935, v1936, v1941, v1980, v1984, v1986, v1988, v2398, v4332,
            hitRadius, v6559, v6564, v6565, v6566, v6567, v6568, v6569, v6570, v6571, v6575);
        v7292 = projectShadowResult.v7292;
        v7293 = projectShadowResult.v7293;
        v7294 = projectShadowResult.v7294;
        v7295 = projectShadowResult.v7295;
        v7296 = projectShadowResult.v7296;
        v7297 = projectShadowResult.v7297;
        v7298 = projectShadowResult.v7298;
        v7299 = projectShadowResult.v7299;
        v7300 = projectShadowResult.v7300;
        v7301 = projectShadowResult.v7301;
        v7302 = projectShadowResult.v7302;
        v7303 = projectShadowResult.v7303;
        v7304 = projectShadowResult.v7304;
        v7305 = projectShadowResult.v7305;
        v7306 = projectShadowResult.v7306;
        v7307 = projectShadowResult.v7307;
        v7308 = projectShadowResult.v7308;
        v7309 = projectShadowResult.v7309;
        v7310 = projectShadowResult.v7310;
    }
    float v7311 = v6587 * v1942;
    float v7312 = select(v2247, v7311, v1942);
    uint v7313 = (lightingFlags >> 1u) & 1u;
    uint v7315 = select(v2247, select(v6689, 0x3f800000u, 0u), v6688);
    uint4 v7319 = asuint(constants0[115u]);
    uint4 v7324 = asuint(constants0[116u]);
    float v7328 = asfloat(v7315);
    float v7329 = asfloat(probeData.Load((1808u + dataBias))) * v7328;
    float v7330 = select(v2247, v7329, v7328);
    uint v7331 = select(v2247, v7319.z, v7293);
    uint v7332 = select(v2247, v7319.y, v7298);
    uint v7333 = select(v2247, v7324.z, v7299);
    uint v7334 = select(v2247, v7324.y, v7300);
    uint v7335 = select(v2247, v7324.x, v7301);
    uint v7336 = select(v2247, v7319.x, v7294);

    uint v7482, v7483, v7484, v7485, v7486, v7487;
    uint v7488, v7489, v7490, v7491, v7492, v7493;
    uint v7494, v7495;
    if ((v7319.w & 8u) == 0u)
    {
        v7482 = v7331;
        v7483 = v7336;
        v7484 = v7332;
        v7485 = v7333;
        v7486 = v7334;
        v7487 = v7335;
        v7488 = v7302;
        v7489 = v7303;
        v7490 = v7304;
        v7491 = v7305;
        v7492 = v7306;
        v7493 = v7307;
        v7494 = v7308;
        v7495 = v7309;
    }
    else
    {
        float4 v7340 = constants4[0u];
        float4 v7345 = constants4[1u];
        float v7351 = asfloat(v7331);
        float v7352 = v815 - v7345.x;
        float v7356 = v815 - v7340.x;
        float v7361 = asfloat(v7336);
        precise float v7366 = v7352 * rcp(v7345.z);
        float v7369 = select(v2247, select((v7352 == 0.0f), 0.0f, v7366), v7351);
        float v7376 = select(v2247, mad((-(v824 - v7345.y)), rcp(v7345.w), 1.0f), v7361);
        precise float v7377 = v7356 * rcp(v7340.z);
        float v7380 = asfloat(v7309);
        float v7381 = select(v2247, select((v7356 == 0.0f), 0.0f, v7377), v7380);
        float v7385 = select(v2247, mad((-(v824 - v7340.y)), rcp(v7340.w), 1.0f), asfloat(v7310));
        float4 v7386 = image30.SampleLevel(filter2, float2(v7369, v7376), 0.0f);
        float4 v7391 = image29.SampleLevel(filter2, float2(v7381, v7385), 0.0f);
        float4 v7398 = image31.SampleLevel(filter2, float2(v7369, v7376), 0.0f);
        uint v7407 = select(v2247, asuint(v7398.x), v7305);
        uint v7408 = select(v2247, asuint(v7398.y), v7306);
        uint v7409 = select(v2247, asuint(v7398.z), v7307);
        uint v7410 = select(v2247, asuint(v7398.w), v7308);
        float4 v7411 = image28.SampleLevel(filter2, float2(v7381, v7385), 0.0f);
        float v7420 = abs((mad(-0.5f, v7345.z, v815) - v7345.x));
        precise float v7421 = v7420 * rcp((v7345.z * 0.5f));
        float v7424 = saturate(select((v7420 == 0.0f), 0.0f, v7421));
        float v7425 = abs((mad(-0.5f, v7345.w, v824) - v7345.y));
        precise float v7426 = v7425 * rcp((v7345.w * 0.5f));
        float v7429 = saturate(select((v7425 == 0.0f), 0.0f, v7426));
        float v7433 = saturate((5.0000005f * (-0.8f + max(v7424, v7429))));
        float v7436 = (v7433 * v7433) * mad(-2.0f, v7433, 3.0f);
        float v7439 = asfloat(select(v2247, asuint(v7391.z), v7304));
        float v7443 = v7411.y - v7398.y;
        uint v7445 = asuint(select(v2247, v7443, v7380));
        float v7451 = mad(v7436, (v7391.w - v7386.w), v7386.w);
        float v7453 = mad(v7436, (v7411.w - v7398.w), v7398.w);
        uint v7455 = asuint(select(v2247, v7453, asfloat(v7303)));
        float v7456 = mad(v7436, v7443, v7398.y);
        uint v7458 = asuint(select(v2247, v7456, asfloat(v7302)));
        float v7459 = mad(v7436, (v7411.z - v7398.z), v7398.z);
        uint v7461 = asuint(select(v2247, v7459, v7439));
        float v7462 = mad(v7436, (v7439 - v7386.z), v7386.z) * v7451;
        uint v7464 = asuint(select(v2247, v7462, v7351));
        float v7465 = mad(v7436, (v7391.x - v7386.x), v7386.x) * v7451;
        uint v7467 = asuint(select(v2247, v7465, v7361));
        float v7468 = mad(v7436, (v7391.y - v7386.y), v7386.y) * v7451;
        uint v7470 = asuint(select(v2247, v7468, asfloat(v7332)));
        float v7471 = mad(v7436, (v7411.x - v7398.x), v7398.x) * v7453;
        uint v7473 = asuint(select(v2247, v7471, asfloat(v7335)));
        float v7475 = select(v2247, (v7456 * v7453), asfloat(v7334));
        uint v7476 = asuint(v7475);
        float v7478 = select(v2247, (v7459 * v7453), asfloat(v7333));
        uint v7479 = asuint(v7478);
        v7482 = v7464;
        v7483 = v7467;
        v7484 = v7470;
        v7485 = v7479;
        v7486 = v7476;
        v7487 = v7473;
        v7488 = v7458;
        v7489 = v7455;
        v7490 = v7461;
        v7491 = v7407;
        v7492 = v7408;
        v7493 = v7409;
        v7494 = v7410;
        v7495 = v7445;
    }

    uint v7531, v7532, v7533, v7534, v7535, v7536;
    if ((v7319.w & 40u) != 40u)
    {
        v7531 = v7482;
        v7532 = v7483;
        v7533 = v7484;
        v7534 = v7485;
        v7535 = v7486;
        v7536 = v7487;
    }
    else
    {
        float v7500 = asfloat(v7483);
        float v7502 = select(v2247, (asfloat(v7319.x) * v7500), v7500);
        uint v7503 = asuint(v7502);
        float v7505 = asfloat(v7484);
        float v7507 = select(v2247, (asfloat(v7319.y) * v7505), v7505);
        uint v7508 = asuint(v7507);
        float v7510 = asfloat(v7482);
        float v7512 = select(v2247, (asfloat(v7319.z) * v7510), v7510);
        uint v7513 = asuint(v7512);
        float v7515 = asfloat(v7487);
        float v7517 = select(v2247, (asfloat(v7324.x) * v7515), v7515);
        uint v7518 = asuint(v7517);
        float v7520 = asfloat(v7486);
        float v7522 = select(v2247, (asfloat(v7324.y) * v7520), v7520);
        uint v7523 = asuint(v7522);
        float v7525 = asfloat(v7485);
        float v7527 = select(v2247, (asfloat(v7324.z) * v7525), v7525);
        uint v7528 = asuint(v7527);
        v7531 = v7513;
        v7532 = v7503;
        v7533 = v7508;
        v7534 = v7528;
        v7535 = v7523;
        v7536 = v7518;
    }

    uint v7596, v7597, v7598, v7599, v7600, v7601;
    uint v7602, v7603, v7604, v7605, v7606;
    if ((v7319.w & 16u) == 0u)
    {
        v7596 = v7531;
        v7597 = v7532;
        v7598 = v7533;
        v7599 = v7534;
        v7600 = v7535;
        v7601 = v7536;
        v7602 = v7488;
        v7603 = v7489;
        v7604 = v7490;
        v7605 = v7491;
        v7606 = v7492;
    }
    else
    {
        float4 v7540 = constants0[112u];
        float4 v7545 = constants0[113u];
        float v7549 = asfloat(v7532);
        float v7550 = v7540.x - v7549;
        uint v7553 = asuint(select(v2247, v7550, asfloat(v7488)));
        float v7554 = asfloat(v7533);
        float v7555 = v7540.y - v7554;
        uint v7558 = asuint(select(v2247, v7555, asfloat(v7489)));
        float v7559 = asfloat(v7531);
        float v7560 = v7540.z - v7559;
        uint v7563 = asuint(select(v2247, v7560, asfloat(v7490)));
        float v7564 = asfloat(v7536);
        float v7566 = asfloat(v7535);
        float v7567 = v7545.y - v7566;
        uint v7570 = asuint(select(v2247, v7567, asfloat(v7491)));
        float v7571 = asfloat(v7534);
        float v7572 = v7545.z - v7571;
        uint v7575 = asuint(select(v2247, v7572, asfloat(v7492)));
        float v7577 = select(v2247, mad(v7540.w, v7550, v7549), v7549);
        uint v7578 = asuint(v7577);
        float v7580 = select(v2247, mad(v7540.w, v7555, v7554), v7554);
        uint v7581 = asuint(v7580);
        float v7583 = select(v2247, mad(v7540.w, v7560, v7559), v7559);
        uint v7584 = asuint(v7583);
        float v7586 = select(v2247, mad(v7540.w, (v7545.x - v7564), v7564), v7564);
        uint v7587 = asuint(v7586);
        float v7589 = select(v2247, mad(v7540.w, v7567, v7566), v7566);
        uint v7590 = asuint(v7589);
        float v7592 = select(v2247, mad(v7540.w, v7572, v7571), v7571);
        uint v7593 = asuint(v7592);
        v7596 = v7584;
        v7597 = v7578;
        v7598 = v7581;
        v7599 = v7593;
        v7600 = v7590;
        v7601 = v7587;
        v7602 = v7553;
        v7603 = v7558;
        v7604 = v7563;
        v7605 = v7570;
        v7606 = v7575;
    }
    float v7611 = asfloat(v7597);
    float v7613 = select(v2247, max(asfloat(v7601), v7611), v7611);
    float v7615 = asfloat(v7598);
    float v7617 = select(v2247, max(asfloat(v7600), v7615), v7615);
    float v7618 = asfloat(v7599);
    float v7621 = select(v2247, max(v7618, asfloat(v7596)), v7618);
    float v7624 = select(v2247, max(asfloat(v1940), (0.5f * hitDistance)), asfloat(v7602));
    bool v7625 = select(v1969, v2399, true);

    uint v7663, v7664, v7665, v7666, v7667, v7668;
    if (or((5u < v6615), v7625))
    {
        uint v7660 = asuint(v6621);
        uint v7661 = select(v2247, 0xffffffffu, v1941);
        v7663 = v7661;
        v7664 = v6600;
        v7665 = v6596;
        v7666 = v6592;
        v7667 = v6615;
        v7668 = v7660;
    }
    else
    {
        precise float v7629 = v6591 * inv6621;
        precise float v7632 = v6595 * inv6621;
        precise float v7635 = v6599 * inv6621;
        float v7638 = mad(select((v6591 == 0.0f), 0.0f, v7629), 0.5f, 0.5f);
        float v7639 = mad(select((v6595 == 0.0f), 0.0f, v7632), 0.5f, 0.5f);
        float v7640 = mad(select((v6599 == 0.0f), 0.0f, v7635), 0.5f, 0.5f);
        float v7644 = float(int(lightGridSize));
        uint v7645 = asuint(v7644);
        uint v7646 = lightGridSize * v6615;
        float v7648 = v7644 * v7639;
        uint v7649 = asuint(v7648);
        uint v7655 = (v7646 + uint((v7644 * v7638))) * lightGridSize;
        uint v7657 = (v7655 + uint(v7648)) * lightGridSize;
        uint v7658 = v7657 + uint((v7644 * v7640));
        v7663 = v7658;
        v7664 = v7657;
        v7665 = v7649;
        v7666 = v7655;
        v7667 = v7646;
        v7668 = v7645;
    }
    bool v7669 = 0xffffffffu != v7663;
    uint v7672 = select(v2247, select(v7669, (v7663 << 3u), 0xffffffffu), v7663);
    bool v7673 = select(v7669, v7625, true);

    uint v7696, v7697, v7698, v7699, v7700;
    if (v7673)
    {
        uint v7691 = select(v2247, 0u, v7664);
        uint v7692 = select(v2247, 1u, v7667);
        uint v7693 = select(v2247, 0u, v7665);
        uint v7694 = select(v2247, 0u, v7596);
        v7696 = v7691;
        v7697 = v7693;
        v7698 = v7666;
        v7699 = v7692;
        v7700 = v7694;
    }
    else
    {
        float4 v7676 = values10[min(v7672, 0x07ffffffu)];
        uint v7678 = asuint(v7676.x);
        uint v7679 = 0xffffff7fu & v7678;
        uint v7682 = 255u & v7678;
        uint v7683 = 0xffffff00u & v7678;
        bool v7685 = select((1u == ((v7678 >> 7u) & 1u)), false, v769);
        uint v7686 = select(v7685, 0u, 1u);
        bool v7688 = and((0u != v7679), select(v926, v1980, true));
        uint v7689 = select(v7688, 1u, 0u);
        v7696 = v7683;
        v7697 = v7682;
        v7698 = v7679;
        v7699 = v7686;
        v7700 = v7689;
    }
    uint v7701 = asuint(v7624);
    bool v7705 = and((0.0f < v7330), and((0u != v7699), v1969));
    bool v7706 = select(v7705, v2399, true);

    uint v7878, v7879, v7880, v7881, v7882, v7883;
    uint v7884, v7885, v7886, v7887, v7888;
    if (v7706)
    {
        uint v7873 = asuint(v7330);
        uint v7874 = select(v2247, 0u, v7698);
        uint v7875 = select(v2247, 0u, v7699);
        uint v7876 = select(v2247, 0u, v7668);
        v7878 = v7874;
        v7879 = v7875;
        v7880 = v7876;
        v7881 = v7873;
        v7882 = v7292;
        v7883 = v7295;
        v7884 = v7296;
        v7885 = v7297;
        v7886 = v7600;
        v7887 = v7601;
        v7888 = v7701;
    }
    else
    {
        precise float v7710 = 0.25f * log2((0.000125f * v811));
        uint v7712 = (dispatchWords.y >> 4u) & 12u;
        float3 v7714 = asfloat(params3.Load3((288u + v7712)));
        float3 v7720 = asfloat(params3.Load3((316u + v7712)));
        float4 v7724 = ramp21.SampleLevel(filter2, exp2(v7710), 0.0f);
        uint v7727 = asuint(v7724.y);
        uint v7729 = asuint(v7724.z);
        float3 v7731 = asfloat(params3.Load3((328u + v7712)));
        float v7738 = asfloat(params2.Load((180u + ((dispatchWords.y >> 2u) & 12u))));
        float v7744 = -v7714.z;
        float v7745 = mad(v7744, v1988, mad((-v7714.x), v1986, (-(v7714.y * v1984))));
        uint v7748 = asuint(sqrt(abs(v7745)));
        bool v7750 = select(v926, v1980, true);
        uint v7753 = select(and((0.0f > v7745), v7750), (v7748 ^ 0x80000000u), v7748);
        float v7755 = asfloat(v7292);
        float4 v7768 = image8.SampleLevel(filter2, float2(mad(asfloat(v7753), 0.5f, 0.5f), 1.0f), 0.0f);
        float v7769 = v7768.x;
        float v7770 = v7768.y;
        float v7775 = asfloat(v1929);
        float v7776 = mad((v7731.x + -1.0f), v7775, 1.0f);
        uint v7777 = asuint(v7776);
        float v7778 = v7720.x * (v7738 * ((asfloat(v7295) * v7755) * v7330));
        float v7779 = v7720.y * (v7738 * ((asfloat(v7296) * v7755) * v7330));
        float v7780 = v7720.z * (v7738 * ((asfloat(v7297) * v7755) * v7330));
        float v7784 = v7779 * v7724.y;
        uint v7785 = asuint(v7784);
        float v7787 = (v7778 * v7724.x) * v7776;
        float v7788 = v7784 * mad((v7731.y + -1.0f), v7775, 1.0f);
        uint v7789 = asuint(v7788);
        float v7790 = (v7780 * v7724.z) * mad((v7731.z + -1.0f), v7775, 1.0f);
        uint v7791 = asuint(v7790);
        bool v7793 = select((0.0f < v848), v2398, true);

        float v7842;
        uint v7843, v7844, v7845, v7846, v7847, v7848;
        if (v7793)
        {
            v7842 = v7787;
            v7843 = v7791;
            v7844 = v7789;
            v7845 = v7777;
            v7846 = v7785;
            v7847 = v7727;
            v7848 = v7729;
        }
        else
        {
            bool v7799 = or((0.0f < v7790), or((0.0f < v7788), (0.0f < v7787)));
            bool v7800 = select(v7799, v2398, true);
            if (v7800)
            {
                v7842 = v7787;
                v7843 = v7791;
                v7844 = v7789;
                v7845 = v7777;
                v7846 = v7785;
                v7847 = v7727;
                v7848 = v7729;
            }
            else
            {
                float v7802 = max(0.0001f, v7744);
                float v7808 = 1.0f - min(v7802, 1.0f);
                float v7809 = v7808 * v7808;
                uint v7810 = asuint(v7809);
                float v7812 = max(0.0f, (rcp(v7802) * v848));
                float v7816 = v7809 * v7809;
                uint v7817 = asuint(v7816);
                float v7818 = exp2(((-1.442695f * v7613) * v7812));
                uint v7819 = asuint(v7818);
                float v7821 = exp2(((-1.442695f * v7617) * v7812));
                uint v7822 = asuint(v7821);
                float v7823 = mad((v7816 * v7808), -0.98f, 0.98f);
                precise float v7825 = v7818 * v7787;
                precise float v7828 = v7821 * v7788;
                float v7831 = select((v7787 == 0.0f), 0.0f, v7825) * v7823;
                precise float v7832 = exp2(((-1.442695f * v7621) * v7812)) * v7790;
                float v7835 = select((v7788 == 0.0f), 0.0f, v7828) * v7823;
                uint v7836 = asuint(v7835);
                float v7837 = select((v7790 == 0.0f), 0.0f, v7832) * v7823;
                uint v7838 = asuint(v7837);
                v7842 = v7831;
                v7843 = v7838;
                v7844 = v7836;
                v7845 = v7819;
                v7846 = v7822;
                v7847 = v7817;
                v7848 = v7810;
            }
        }
        float v7850 = asfloat(v1937);
        float v7854 = 0.31830987f * asfloat(v1939);
        bool v7857 = and((0.0f < v7850), and((16u == v1938), v7750));
        uint v7858 = select(v7857, asuint(v7854), 0x3ea2f983u);
        float v7860 = select(v7857, (0.95492953f * v7850), 0.0f) * v7770;
        float v7862 = mad(select(v7857, v7854, 0.31830987f), v7769, v7860);
        uint v7863 = asuint(v7862);
        uint v7865 = asuint((v7862 * v7842));
        uint v7868 = asuint((v7862 * asfloat(v7844)));
        uint v7871 = asuint((v7862 * asfloat(v7843)));
        v7878 = v7871;
        v7879 = v7868;
        v7880 = v7865;
        v7881 = v7843;
        v7882 = v7844;
        v7883 = v7863;
        v7884 = v7858;
        v7885 = v7845;
        v7886 = v7846;
        v7887 = v7847;
        v7888 = v7848;
    }
    uint v7893 = select(and((v7313 == 1u), (0u != v6688)), asuint(v7311), 0u);
    uint v7894 = select(v2247, v7893, v6687);
    uint v7897 = asuint(v7621);
    uint v7899 = select(and(v2247, (0.0f < asfloat(v1941))), v7701, v1940);
    bool v7900 = 0u != v7700;
    float v7901 = asfloat(v7894);
    bool v7902 = 0.0f < v7901;
    bool v7905 = select(and(v7902, and(v7900, v1969)), v2399, true);
    uint v7912 = uint(anyInProbe(wave, 16u, (!v7905)));

    uint v10529, v10530, v10531, v10532, v10533, v10534;
    uint v10535, v10536, v10537, v10538, v10539, v10540;
    uint v10541, v10542, v10543, v10544, v10545, v10546;
    uint v10547, v10548, v10549, v10550;
    if (v7912 == 0u)
    {
        uint v10526 = asuint(v7613);
        uint v10527 = asuint(v7617);
        v10529 = v7878;
        v10530 = v7879;
        v10531 = v7880;
        v10532 = v7881;
        v10533 = v7882;
        v10534 = v7700;
        v10535 = v10526;
        v10536 = v7883;
        v10537 = v7884;
        v10538 = v7885;
        v10539 = v10527;
        v10540 = v7897;
        v10541 = v7886;
        v10542 = v7887;
        v10543 = v7888;
        v10544 = v7603;
        v10545 = v7604;
        v10546 = v7605;
        v10547 = v7606;
        v10548 = v7493;
        v10549 = v7494;
        v10550 = v7495;
    }
    else
    {
        ScanDirectLightsResult scanDirectLightsResult = scanDirectLights(
            wave, dispatchWords, dataBias, hitTag, inactive, v767, v768, v800, v802, v804, v848, v926,
            v1929, v1937, v1938, v1939, v1980, v1984, v1986, v1988, v2245, v2247, v2399, v7493, v7494,
            v7495, v7603, v7604, v7605, v7606, v7613, v7617, v7621, v7672, v7696, v7697, v7700, v7878,
            v7879, v7880, v7881, v7882, v7883, v7884, v7885, v7886, v7887, v7888, v7897, v7899, v7900,
            v7901, v7902);
        v10529 = scanDirectLightsResult.v10529;
        v10530 = scanDirectLightsResult.v10530;
        v10531 = scanDirectLightsResult.v10531;
        v10532 = scanDirectLightsResult.v10532;
        v10533 = scanDirectLightsResult.v10533;
        v10534 = scanDirectLightsResult.v10534;
        v10535 = scanDirectLightsResult.v10535;
        v10536 = scanDirectLightsResult.v10536;
        v10537 = scanDirectLightsResult.v10537;
        v10538 = scanDirectLightsResult.v10538;
        v10539 = scanDirectLightsResult.v10539;
        v10540 = scanDirectLightsResult.v10540;
        v10541 = scanDirectLightsResult.v10541;
        v10542 = scanDirectLightsResult.v10542;
        v10543 = scanDirectLightsResult.v10543;
        v10544 = scanDirectLightsResult.v10544;
        v10545 = scanDirectLightsResult.v10545;
        v10546 = scanDirectLightsResult.v10546;
        v10547 = scanDirectLightsResult.v10547;
        v10548 = scanDirectLightsResult.v10548;
        v10549 = scanDirectLightsResult.v10549;
        v10550 = scanDirectLightsResult.v10550;
    }
    float v10553 = asfloat(v6547);
    float v10555 = select(v2247, (asfloat(v10531) + v10553), v10553);
    uint v10556 = asuint(v10555);
    float v10558 = asfloat(v6545);
    float v10560 = select(v2247, (asfloat(v10530) + v10558), v10558);
    uint v10561 = asuint(v10560);
    float v10564 = select(v2247, (asfloat(v10529) + v6544), v6544);
    if ((lightingFlags & 2u) == 0u)
    {
        result.v11130 = v1935;
        result.v11131 = v1936;
        result.v11132 = v1937;
        result.v11133 = v1938;
        result.v11134 = v1939;
        result.v11135 = v7899;
        result.v11136 = v7672;
        result.v11137 = v7312;
        result.v11138 = v10564;
        result.v11139 = v10561;
        result.v11140 = v10556;
        result.v11141 = v7894;
        result.v11142 = v7696;
        result.v11143 = v7697;
        result.v11144 = v10529;
        result.v11145 = v10530;
        result.v11146 = v10531;
        result.v11147 = v10532;
        result.v11148 = v10533;
        result.v11149 = v10534;
        result.v11150 = v10535;
        result.v11151 = v10536;
        result.v11152 = v10537;
        result.v11153 = v10538;
        result.v11154 = v10539;
        result.v11155 = v10540;
        result.v11156 = v10541;
        result.v11157 = v10542;
        result.v11158 = v10543;
        result.v11159 = v10544;
        result.v11160 = v10545;
        result.v11161 = v10546;
        result.v11162 = v10547;
        result.v11163 = v10548;
        result.v11164 = v10549;
        result.v11165 = v10550;
    }
    else
    {
        // Reconstruct the material coordinates and filter the layer data.
        uint v10569 = params1.Load((1804u + (dispatchWords.y & 12u)));
        bool v10574 = and((((v10569 >> 4u) & 1u) == 1u), needsUpdate);
        bool v10575 = select(v10574, or(v926, v945), true);

        uint v11094, v11095, v11096, v11097, v11098, v11099;
        uint v11100;
        float v11101, v11102;
        uint v11103, v11104, v11105, v11106, v11107, v11108;
        uint v11109, v11110, v11111, v11112, v11113, v11114;
        uint v11115, v11116, v11117, v11118, v11119, v11120;
        uint v11121, v11122, v11123, v11124, v11125, v11126;
        if (v10575)
        {
            v11094 = v1935;
            v11095 = v1936;
            v11096 = v1937;
            v11097 = v1938;
            v11098 = v1939;
            v11099 = v7899;
            v11100 = v7672;
            v11101 = v7312;
            v11102 = v10564;
            v11103 = v10561;
            v11104 = v10556;
            v11105 = v7894;
            v11106 = v7696;
            v11107 = v7697;
            v11108 = v10529;
            v11109 = v10530;
            v11110 = v10531;
            v11111 = v10532;
            v11112 = v10533;
            v11113 = v10534;
            v11114 = v10535;
            v11115 = v10536;
            v11116 = v10537;
            v11117 = v10538;
            v11118 = v10539;
            v11119 = v10540;
            v11120 = v10541;
            v11121 = v10542;
            v11122 = v10543;
            v11123 = v10544;
            v11124 = v10545;
            v11125 = v10546;
            v11126 = v10547;
        }
        else
        {
            SampleMaterialLayersResult sampleMaterialLayersResult = sampleMaterialLayers(
                dispatchWords, v179, v800, v802, v804, v811, v1935, v1936, v1937, v1938, v1939, v1984,
                v1986, v1988, v7312, v7899, v10529, v10530, v10531, v10532, v10533, v10534, v10535, v10536,
                v10537, v10538, v10539, v10540, v10541, v10542, v10543, v10544, v10545, v10546, v10547,
                v10555, v10556, v10560, v10561, v10564);
            v11094 = sampleMaterialLayersResult.v11094;
            v11095 = sampleMaterialLayersResult.v11095;
            v11096 = sampleMaterialLayersResult.v11096;
            v11097 = sampleMaterialLayersResult.v11097;
            v11098 = sampleMaterialLayersResult.v11098;
            v11099 = sampleMaterialLayersResult.v11099;
            v11100 = sampleMaterialLayersResult.v11100;
            v11101 = sampleMaterialLayersResult.v11101;
            v11102 = sampleMaterialLayersResult.v11102;
            v11103 = sampleMaterialLayersResult.v11103;
            v11104 = sampleMaterialLayersResult.v11104;
            v11105 = sampleMaterialLayersResult.v11105;
            v11106 = sampleMaterialLayersResult.v11106;
            v11107 = sampleMaterialLayersResult.v11107;
            v11108 = sampleMaterialLayersResult.v11108;
            v11109 = sampleMaterialLayersResult.v11109;
            v11110 = sampleMaterialLayersResult.v11110;
            v11111 = sampleMaterialLayersResult.v11111;
            v11112 = sampleMaterialLayersResult.v11112;
            v11113 = sampleMaterialLayersResult.v11113;
            v11114 = sampleMaterialLayersResult.v11114;
            v11115 = sampleMaterialLayersResult.v11115;
            v11116 = sampleMaterialLayersResult.v11116;
            v11117 = sampleMaterialLayersResult.v11117;
            v11118 = sampleMaterialLayersResult.v11118;
            v11119 = sampleMaterialLayersResult.v11119;
            v11120 = sampleMaterialLayersResult.v11120;
            v11121 = sampleMaterialLayersResult.v11121;
            v11122 = sampleMaterialLayersResult.v11122;
            v11123 = sampleMaterialLayersResult.v11123;
            v11124 = sampleMaterialLayersResult.v11124;
            v11125 = sampleMaterialLayersResult.v11125;
            v11126 = sampleMaterialLayersResult.v11126;
        }
        result.v11130 = v11094;
        result.v11131 = v11095;
        result.v11132 = v11096;
        result.v11133 = v11097;
        result.v11134 = v11098;
        result.v11135 = v11099;
        result.v11136 = v11100;
        result.v11137 = v11101;
        result.v11138 = v11102;
        result.v11139 = v11103;
        result.v11140 = v11104;
        result.v11141 = v11105;
        result.v11142 = v11106;
        result.v11143 = v11107;
        result.v11144 = v11108;
        result.v11145 = v11109;
        result.v11146 = v11110;
        result.v11147 = v11111;
        result.v11148 = v11112;
        result.v11149 = v11113;
        result.v11150 = v11114;
        result.v11151 = v11115;
        result.v11152 = v11116;
        result.v11153 = v11117;
        result.v11154 = v11118;
        result.v11155 = v11119;
        result.v11156 = v11120;
        result.v11157 = v11121;
        result.v11158 = v11122;
        result.v11159 = v11123;
        result.v11160 = v11124;
        result.v11161 = v11125;
        result.v11162 = v11126;
        result.v11163 = v10548;
        result.v11164 = v10549;
        result.v11165 = v10550;
    }
    return result;
}

struct ApplyFirstVolumesResult
{
    uint v14835, v14836, v14837, v14838, v14839, v14840, v14841;
    uint v14842, v14843, v14844;
    float v14845;
    uint v14846, v14847, v14848, v14849, v14850, v14851, v14852;
    uint v14853, v14854, v14855, v14856, v14857, v14858, v14859;
    uint v14860, v14861, v14862, v14863, v14864, v14865, v14866;
};

ApplyFirstVolumesResult applyFirstVolumes(
    uint wave, uint4 dispatchWords, float4 v179, float v424, float v426, float exposure, bool needsUpdate,
    bool inactive, bool v769, bool nearHit, uint recordDescriptor, bool useRecordBias, ByteAddressBuffer lightRecords,
    float v798, bool v905, bool v926, bool v1980, bool v2398, bool v3346, uint v6546, uint v6548,
    uint v6549, uint v11141, uint v11142, uint v11143, uint v11144, uint v11145, uint v11146, uint v11147,
    uint v11148, uint v11149, uint v11150, uint v11151, uint v11152, uint v11153, uint v11154,
    uint v11155, uint v11156, uint v11157, uint v11158, uint v11159, uint v11160, uint v11161,
    uint v11162, uint v11163, uint v11164, uint v11165, float v11327, bool v11348, float v11385,
    bool v11387, bool v11391, float v11427, uint v11428, uint v11429, bool v11432, float v11439,
    float v11442, bool v11443, float2 v11445, float4 v11448, float4 v11451, float v11462, float v11475,
    float v11492, float v11493, float v11521, uint v11531, uint v11533, float v11536, uint v11537,
    float v11538, bool v11539, bool v11540)
{
    ApplyFirstVolumesResult result;
    bool v11552 = and(v11539, v11432);
    float v11553 = asfloat(v11429);
    float v11554 = v11553 - v179.y;
    float v11556 = select(v11552, v11554, asfloat(v11537));
    float v11557 = asfloat(v11428);
    float v11558 = v11557 - v179.x;
    float v11560 = select(v11552, v11558, select(v11432, 1.0f, v11521));
    float v11561 = v11427 - v179.z;
    float v11563 = select(v11552, v11561, asfloat(v11531));
    float v11564 = v11448.y + v11451.z;
    float v11565 = v11554 - v11445.y;
    float v11567 = v11558 - v11445.x;
    float v11569 = v11451.z + v11561;
    float v11575 = mad(v11569, v11569, mad(v11567, v11567, (v11565 * v11565)));
    float v11576 = mad(v11569, v798, mad(v11567, v424, (v11565 * v426)));
    float v11577 = v11576 * 2.0f;
    float v11582 = mad(v11577, v11577, (-(v11442 * mad((-v11564), v11564, v11575))));
    float v11583 = select(v11552, v11582, v11427);
    bool v11586 = and(v11539, select(v11443, false, v11432));
    bool v11587 = select((0.0f > v11583), false, v11586);
    float v11588 = sqrt(v11583);
    float v11589 = select(v11552, -1.0f, select(v11432, 0.0f, v11493));
    float v11590 = select(v11552, -1.0f, select(v11432, 1.0f, v11475));
    float v11593 = (-v11577) - v11588;
    float v11594 = v11588 - v11577;
    precise float v11595 = v11593 * v11492;
    bool v11597 = v11492 == 0.0f;
    float v11599 = select(or((v11593 == 0.0f), v11597), 0.0f, v11595);
    float v11600 = select(v11587, v11599, v11590);
    precise float v11601 = v11594 * v11492;
    float v11604 = select(or((v11594 == 0.0f), v11597), 0.0f, v11601);
    float v11605 = select(v11587, v11604, v11589);
    float4 v11606 = constants2[2u];
    float v11612 = mad(0.001f, v11554, (-v11606.z));
    float v11616 = mad(0.001f, v11558, (-v11606.y));
    float v11618 = select(v11552, v11616, asfloat(v6546));
    float v11621 = v11606.x + mad(0.001f, v11561, (-v11606.w));
    float v11622 = select(v11552, v11621, v11327);
    float v11625 = mad(v11621, v798, mad(v11616, v424, (v11612 * v426)));
    float v11626 = v11625 * 2.0f;
    float v11627 = select(v11552, v11626, v11557);
    float v11628 = mad(v11621, v11621, mad(v11616, v11616, (v11612 * v11612)));
    float v11630 = mad((-v11606.x), v11606.x, v11628);
    float v11631 = select(v11552, v11630, v11553);
    float v11635 = select(v11552, mad(v11626, v11626, (-(v11442 * v11630))), v11442);
    bool v11637 = select((0.0f > v11635), false, v11586);
    float v11638 = sqrt(v11635);
    float v11639 = select(v11552, -1.0f, select(v11432, 0.0f, v11462));
    float v11642 = (-v11627) - v11638;
    float v11643 = select(v11552, -1.0f, select(v11587, v11492, v11583));
    float v11644 = v11638 - v11627;
    precise float v11645 = v11642 * v11492;
    float v11648 = select(or((v11642 == 0.0f), v11597), 0.0f, v11645);
    float v11649 = select(v11637, v11648, v11643);
    precise float v11650 = v11644 * v11492;
    float v11653 = select(or((v11644 == 0.0f), v11597), 0.0f, v11650);
    float v11654 = select(v11637, v11653, v11639);
    float v11656 = select(v11552, (1000.0f * v11649), select(v11637, v11492, v11635));
    uint v11657 = asuint(v11656);
    float v11659 = select(v11552, (1000.0f * v11654), v11654);
    bool v11660 = 0.0f < v11656;
    bool v11661 = 0.0f < v11659;
    bool v11664 = select(and(v11661, and(v11660, v11539)), v11540, true);

    float v11686;
    uint v11687;
    if (v11664)
    {
        v11686 = v11659;
        v11687 = v11657;
    }
    else
    {
        float v11669 = asfloat(params4.Load((56u + ((dispatchWords.y >> 6u) & 12u))));
        bool v11671 = v11669 < v11536;
        bool v11675 = select(v926, select(v3346, false, v769), (!v3346));
        bool v11676 = select(v11348, v11675, select(v926, v769, true));
        bool v11677 = and(v11671, v11676);
        float v11680 = select(v11677, min(min(v11536, v11656), v11659), v11659);
        uint v11683 = select(select(v11671, false, v11676), 1u, select(v11677, 0u, v11657));
        v11686 = v11680;
        v11687 = v11683;
    }
    uint v11690 = select(select(and(v11661, v11660), false, v11552), 1u, v11687);
    float v11698 = select(or((0.0f < v11600), (0.0f < v11605)), min(v11536, max(v11600, v11605)), 0.0f);
    float v11699 = select(and((0u != v11690), v11552), v11698, v11686);
    float v11700 = rsqrt(v11439);
    float4 v11701 = constants0[73u];
    float4 v11705 = constants0[128u];
    float4 v11707 = constants2[11u];
    float4 v11711 = constants2[12u];
    float4 v11713 = constants2[14u];
    float v11717 = min(v11705.z, v11699);
    float v11718 = select(v11552, v11717, v11605);
    float v11719 = v11717 - v11538;
    float v11724 = v11719 * rcp(max(1.0f, round((0.005f * v11719))));
    float v11727 = min(max(1e-06f, v11724), max(0.01f, v11719));
    float v11728 = select(v11552, v11727, v11600);
    float v11730 = min(mad(0.5f, v11727, v11538), v11717);
    float v11731 = mad(v11730, v426, v11556);
    float v11732 = select(v11552, v11731, v11622);
    float v11733 = mad(v11730, v424, v11560);
    float v11735 = select(v11552, v11733, asfloat(v11150));
    float v11736 = mad(v11730, v798, v11563);
    float v11738 = select(v11552, v11736, asfloat(v11690));
    float v11739 = v11731 - v11445.y;
    float v11740 = v11733 - v11445.x;
    float v11741 = v11451.z + v11736;
    precise float v11743 = v11700 * v426;
    precise float v11746 = v11700 * v424;
    precise float v11750 = v11700 * v798;
    float v11754 = saturate((v11713.x * v11538));
    float v11755 = select(v11552, v11754, v11649);
    float v11756 = mad(v11741, v11741, mad(v11740, v11740, (v11739 * v11739)));
    float v11757 = mad(v11701.x, select((v424 == 0.0f), 0.0f, v11746), (v11701.y * select(v905, 0.0f, v11743)));
    float v11758 = sqrt(v11756);
    float v11759 = mad(v11701.z, select((v798 == 0.0f), 0.0f, v11750), v11757);
    float v11761 = v11707.w * (v11707.z - v11754);
    float v11765 = select(v11552, min(max(v11759, -1.0f), 1.0f), v11439);
    float v11766 = v11758 - v11451.z;
    float v11768 = select(v11552, v11766, asfloat(v11151));
    bool v11769 = v11707.z > v11755;
    float v11772 = v11707.z * v11754;
    precise float v11774 = v11772 * rcp((v11761 + v11754));
    float v11776 = select((v11772 == 0.0f), 0.0f, v11774);
    float v11777 = select(and(v11769, v11552), v11776, select(v11552, v11761, v11627));
    bool v11778 = select(v11769, false, v11552);
    float v11782 = 1.0f - v11707.z;
    float v11783 = select(v11778, v11782, v11631);
    float v11785 = (-1.0f + v11755) * v11782;
    float v11786 = select(v11778, v11785, v11649);
    float v11787 = mad(v11785, rcp(((1.000001f - v11755) - v11777)), 1.0f);
    float v11788 = select(v11778, v11787, v11777);
    precise float v11792 = log2(saturate((0.00025f * v11766))) * 0.5f;
    float v11797 = select(v11552, exp2(v11792), v11786);
    float4 v11799 = image16.SampleLevel(filter2, float2(v11797, select(v11552, 0.375f, v11783)), 0.0f);
    float4 v11804 = image16.SampleLevel(filter2, float2(v11797, select(v11552, 0.125f, v11618)), 0.0f);
    float4 v11813 = image16.SampleLevel(filter2, float2(v11797, select(v11552, 0.625f, v11783)), 0.0f);
    float v11823 = v11707.y + -1.0f;
    float v11824 = select(v11552, v11823, v11786);
    float4 v11826 = constants0[72u];
    float v11829 = v11711.y - v11711.x;
    float v11830 = select(v11552, v11829, v11618);
    float v11831 = mad(v11829, saturate(mad(v11758, v11713.y, v11713.z)), v11711.x);
    float v11834 = asfloat(params1.Load((1756u + (dispatchWords.y & 12u))));
    float v11836 = v11831 * mad(v11823, saturate(v11788), 1.0f);
    float v11840 = select(v11552, (v11799.z * v11836), asfloat(v11145));
    float v11843 = select(v11552, (v11799.y * v11836), asfloat(v11146));
    float v11846 = select(v11552, (v11799.x * v11836), asfloat(v11147));
    float v11847 = asfloat(select(v11552, asuint(v11813.z), v11144));
    float v11849 = select(v11552, (v11847 * v11836), v11788);
    float v11851 = max(max(v11846, v11843), v11840);
    float v11853 = select(v11552, v11851, asfloat(v11154));
    float v11854 = asfloat(select(v11552, asuint(v11813.y), v11143));
    float v11856 = select(v11552, (v11854 * v11836), v11783);
    float v11857 = asfloat(select(v11552, asuint(v11813.x), v11142));
    float v11859 = select(v11552, (v11857 * v11836), v11686);
    float v11860 = asfloat(select(v11552, asuint(v11804.z), v11157));
    float v11862 = select(v11552, (v11860 * v11836), v11857);
    float v11864 = select(v11552, (v11804.y * v11836), v11854);
    float v11865 = asfloat(select(v11552, asuint(v11804.x), v11155));
    float v11867 = select(v11552, (v11865 * v11836), v11847);
    float v11869 = select(v11552, (v11826.x * v11851), asfloat(v11149));
    bool v11872 = select(and((v11834 > v11738), v11539), v11540, true);

    float v11937, v11938, v11939;
    uint v11940, v11941, v11942, v11943, v11944, v11945;
    if (v11872)
    {
        uint v11931 = select(v11552, 0u, v11152);
        uint v11932 = select(v11552, 0x3f800000u, v11148);
        uint v11933 = select(v11552, 0u, v6548);
        uint v11934 = select(v11552, 0u, v6549);
        uint v11935 = select(v11552, 0u, v11141);
        v11937 = v11859;
        v11938 = v11849;
        v11939 = v11856;
        v11940 = v11933;
        v11941 = v11934;
        v11942 = v11935;
        v11943 = v11932;
        v11944 = v11931;
        v11945 = v11153;
    }
    else
    {
        float4 v11874 = constants0[33u];
        float4 v11877 = constants0[34u];
        float v11883 = mad((-v11874.y), v11732, (1.0f - v11877.y));
        float4 v11884 = image22.SampleLevel(filter0, float2(mad(v11874.x, v11735, v11877.x), v11883), 0.0f);
        float4 v11888 = constants0[167u];
        float4 v11890 = constants0[179u];
        float v11894 = v11884.x - v11738;
        precise float v11896 = v11894 * rcp((1e-07f + v11888.w));
        float v11899 = saturate(select((v11894 == 0.0f), 0.0f, v11896));
        float v11901 = v11899 * v11884.z;
        uint v11902 = asuint(v11901);
        bool v11904 = and((v11738 < (v11884.y - v11890.x)), select(v926, v1980, true));
        uint v11905 = select(v11904, 0u, 0x3f800000u);
        bool v11907 = select((0.0f < v11901), v2398, true);
        if (v11907)
        {
            v11937 = v11859;
            v11938 = v11849;
            v11939 = v11856;
            v11940 = 0u;
            v11941 = 0u;
            v11942 = 0u;
            v11943 = v11905;
            v11944 = 0u;
            v11945 = v11902;
        }
        else
        {
            float4 v11909 = constants0[51u];
            float4 v11913 = constants0[57u];
            float v11917 = v11909.z * v11901;
            uint v11918 = asuint(v11917);
            float v11919 = v11909.y * v11901;
            uint v11920 = asuint(v11919);
            float v11921 = v11909.x * v11901;
            uint v11922 = asuint(v11921);
            float v11923 = mad(v11913.z, v11901, v11849);
            float v11924 = mad(v11913.y, v11901, v11856);
            float v11925 = mad(v11913.x, v11901, v11859);
            uint v11928 = asuint(max(max(v11921, v11919), v11917));
            v11937 = v11925;
            v11938 = v11923;
            v11939 = v11924;
            v11940 = v11922;
            v11941 = v11920;
            v11942 = v11918;
            v11943 = v11905;
            v11944 = v11928;
            v11945 = v11902;
        }
    }
    float v11946 = rcp(v11448.x);
    float v11947 = asfloat(v11945);
    float v11948 = -v11768;
    precise float v11949 = v11948 * v11946;
    float v11952 = select((v11948 == 0.0f), 0.0f, v11949) + 1.0f;
    float v11953 = saturate(v11952);
    float4 v11954 = constants0[50u];
    float4 v11958 = constants0[132u];
    float4 v11961 = constants0[63u];
    float4 v11963 = constants0[66u];
    float4 v11967 = constants0[67u];
    float v11974 = mad(mad(v11958.z, v11953, v11735), v11961.x, 0.5f);
    float v11976 = mad(mad(v11958.w, v11953, v11732), v11961.x, 0.5f);
    float v11977 = select(v11552, v11976, v11947);
    float v11980 = saturate(mad((-(v11768 - v11967.x)), v11967.y, 1.0f));
    float4 v11981 = image24.SampleLevel(filter6, float2(select(v11552, v11974, v11865), v11977), 0.0f);
    float4 v11984 = constants0[56u];
    float v11990 = saturate(mad((-(v11768 - v11963.x)), v11963.y, 1.0f));
    float v11996 = mad(v11967.z, ((v11980 * v11980) * v11980), (v11963.z * ((v11990 * v11990) * v11990)));
    float v11998 = v11954.y * v11996;
    float v11999 = select(v11552, v11998, v11860);
    float v12000 = v11954.z * v11996;
    float v12002 = select(v11552, v12000, asfloat(v11158));
    float v12003 = asfloat(v11940);
    float v12005 = select(v11552, mad(v11954.x, v11996, v12003), v12003);
    float v12006 = asfloat(v11941);
    float v12008 = select(v11552, mad(v11954.y, v11996, v12006), v12006);
    float v12009 = asfloat(v11942);
    float v12011 = select(v11552, mad(v11954.z, v11996, v12009), v12009);
    float v12013 = max(max((v11954.x * v11996), v11998), v12000);
    float v12015 = select(v11552, mad(v11984.x, v11996, v11937), v11937);
    float v12017 = select(v11552, mad(v11984.y, v11996, v11939), v11939);
    float v12019 = select(v11552, mad(v11984.z, v11996, v11938), v11938);
    float v12022 = select(v11552, (v12013 + asfloat(v11944)), v11865);
    float v12023 = select(v11552, v11981.x, v11947);
    bool v12027 = select(and((abs(v12023) > 0.0f), v11539), v11540, true);

    float v12049;
    uint v12050, v12051;
    if (v12027)
    {
        uint v12047 = select(v11552, 0u, select(v11552, asuint(v11804.y), v11156));
        v12049 = v11768;
        v12050 = v11944;
        v12051 = v12047;
    }
    else
    {
        float4 v12032 = constants0[131u];
        float4 v12034 = constants0[169u];
        float v12036 = -0.05f + v12032.w;
        uint v12037 = asuint(v12036);
        float v12038 = saturate(((v11768 - v11448.x) * v11448.z)) - v12036;
        float v12041 = saturate(mad(-20.0f, v12038, 1.0f)) * v12023;
        uint v12043 = asuint((v12034.w * v12041));
        v12049 = v12041;
        v12050 = v12037;
        v12051 = v12043;
    }
    uint v12053 = asuint(v11840);
    uint v12054 = asuint(v11843);
    uint v12055 = asuint(v11846);
    float v12058 = v179.y + v11732;
    float v12059 = select(v11552, v12058, v12049);
    float v12060 = v179.x + v11735;
    float v12061 = select(v11552, v12060, v11735);
    float v12062 = v179.z + v11738;
    float v12064 = select(v11552, v12062, asfloat(v12050));
    uint v12065 = select(v11552, 0u, select(v11552, asuint(v11981.x), v11945));
    float2 v12069 = asfloat(lightRecords.Load2((select(useRecordBias, (recordDescriptor << 4u), 0u) + 23072u)));
    float4 v12072 = constants0[52u];
    float4 v12076 = constants0[58u];
    float v12081 = select(v11552, (v12069.y * 0.5f), v11732);
    float v12082 = asfloat(v12051);
    float v12087 = rcp(v12081);
    float v12090 = select(v11552, mad(v12072.x, v12082, v12005), v12005);
    float v12092 = select(v11552, mad(v12072.y, v12082, v12008), v12008);
    float v12093 = max((v12072.x * v12082), (v12072.y * v12082));
    float v12095 = select(v11552, max(v12093, (v12072.z * v12082)), asfloat(v11160));
    uint v12096 = asuint(v12095);
    float v12098 = select(v11552, mad(v12072.z, v12082, v12011), v12011);
    float v12100 = select(v11552, mad(v12076.x, v12082, v12015), v12015);
    float v12102 = select(v11552, mad(v12076.y, v12082, v12017), v12017);
    float v12103 = v12022 + v12095;
    precise float v12104 = v12060 * v12087;
    precise float v12107 = v12058 * v12087;
    precise float v12110 = v12062 * v12087;
    float v12113 = v12103 + v11853;
    float v12114 = select(v11552, v12113, v11853);
    uint v12115 = asuint(v12114);
    float v12117 = select(v11552, mad(v11826.y, v12103, v11869), v11869);
    uint v12118 = asuint(v12117);
    float v12119 = mad(select((v12060 == 0.0f), 0.0f, v12104), 0.5f, 0.5f);
    float v12121 = select(v11552, saturate(v12119), v11999);
    uint v12122 = asuint(v12121);
    float v12123 = mad(select((v12058 == 0.0f), 0.0f, v12107), 0.5f, 0.5f);
    float v12125 = select(v11552, saturate(v12123), v12002);
    uint v12126 = asuint(v12125);
    float v12127 = mad(select((v12062 == 0.0f), 0.0f, v12110), 0.5f, 0.5f);
    float v12129 = select(v11552, saturate(v12127), asfloat(v11159));
    uint v12130 = asuint(v12129);
    float v12132 = select(v11552, mad(v12076.z, v12082, v12019), v12019);
    bool v12133 = 0.0f < v12121;
    bool v12134 = 0.0f < v12125;
    bool v12135 = 0.0f < v12129;
    float v12136 = select(v11552, v12113, v12022);
    bool v12139 = and(v12135, and(v12134, and(v12133, v11539)));
    bool v12152 = 1.0f > v12129;
    bool v12151 = 1.0f > v12125;
    bool v12150 = 1.0f > v12121;
    bool v12158 = and(v12150, v12139);
    bool v12159 = and(v12151, v12158);
    bool v12160 = and(v12152, v12159);
    bool v12161 = select(v12160, v11540, true);
    bool v12162 = !v12161;
    uint bounds12147 = votePair(wave, 32u, (!select(v12139, v11540, true)), v12162);

    float v12874, v12875, v12876, v12877, v12878, v12879;
    uint v12880, v12881, v12882, v12883, v12884, v12885;
    float v12886;
    uint v12887, v12888, v12889, v12890, v12891, v12892;
    uint v12893, v12894;
    if ((bounds12147 & 1u) == 0u)
    {
        v12874 = v12100;
        v12875 = v12132;
        v12876 = v12102;
        v12877 = v12090;
        v12878 = v12092;
        v12879 = v12098;
        v12880 = v12053;
        v12881 = v12054;
        v12882 = v12055;
        v12883 = v12118;
        v12884 = v12065;
        v12885 = v12115;
        v12886 = v12136;
        v12887 = v12051;
        v12888 = v12122;
        v12889 = v12126;
        v12890 = v12130;
        v12891 = v12096;
        v12892 = v11161;
        v12893 = v11162;
        v12894 = v11163;
    }
    else
    {
        bool v12155 = and(v12135, and(v12134, and(v12133, v11552)));
        uint v12156 = select(v12155, 0u, v12065);
        float v12157 = select(v12155, v12114, v12136);
        if ((bounds12147 & 2u) == 0u)
        {
            v12874 = v12100;
            v12875 = v12132;
            v12876 = v12102;
            v12877 = v12090;
            v12878 = v12092;
            v12879 = v12098;
            v12880 = v12053;
            v12881 = v12054;
            v12882 = v12055;
            v12883 = v12118;
            v12884 = v12156;
            v12885 = v12115;
            v12886 = v12157;
            v12887 = v12051;
            v12888 = v12122;
            v12889 = v12126;
            v12890 = v12130;
            v12891 = v12096;
            v12892 = v11161;
            v12893 = v11162;
            v12894 = v11163;
        }
        else
        {
            // Test the two mask slices for this cell in increasing bit order.
            bool inVolume12173 = and(v12152, and(v12151, and(v12150, v12155)));
            float v12177 = v12069.x + -1.0f;
            float v12184 = min(v12177, float(uint((v12069.x * v12121))));
            float v12185 = min(v12177, float(uint((v12069.x * v12125))));
            float v12186 = min(v12177, float(uint((v12069.x * v12129))));
            uint v12189 = select(inVolume12173, uint(v12184), v12051);
            uint v12191 = select(inVolume12173, uint(v12185), v12122);
            uint v12192 = uint((v12186 * 2.0f));
            uint v12193 = select(inVolume12173, 0u, v12156);
            float v12194 = select(inVolume12173, v12114, v12157);
            uint v12196 = 0u;
            float v12197 = v12100;
            float v12198 = v12132;
            float v12199 = v12102;
            float v12200 = v12090;
            float v12201 = v12092;
            float v12202 = v12098;
            uint v12203 = v12053;
            uint v12204 = v12054;
            uint v12205 = v12055;
            uint v12206 = v12118;
            uint v12207 = v12193;
            uint v12208 = v12115;
            float v12209 = v12194;
            uint v12210 = v12130;
            uint v12211 = v12096;
            uint v12212 = v11161;
            uint v12213 = v11162;
            uint v12214 = v11163;
            uint v12215 = v11164;
            uint v12216 = v11165;

            float v12847, v12848, v12849, v12850, v12851, v12852;
            uint v12853, v12854, v12855, v12856, v12857, v12858;
            float v12859;
            uint v12860, v12861, v12862, v12863, v12864;
            [loop] while (true)
            {
                uint v12218 = select(inVolume12173, (v12196 + v12192), v12210);
                uint4 v12219 = lightMasks.Load(int4(v12189, v12191, v12218, 0u));
                uint union12479 = combinedMask(wave, 40u, v12196, select(inVolume12173, v12219.x, 0u));

                uint v12865, v12866;
                if (union12479 == 0u)
                {
                    uint v12845 = select(inVolume12173, v12219.x, v12210);
                    v12847 = v12197;
                    v12848 = v12198;
                    v12849 = v12199;
                    v12850 = v12200;
                    v12851 = v12201;
                    v12852 = v12202;
                    v12853 = v12203;
                    v12854 = v12204;
                    v12855 = v12205;
                    v12856 = v12206;
                    v12857 = v12207;
                    v12858 = v12208;
                    v12859 = v12209;
                    v12860 = v12845;
                    v12861 = v12211;
                    v12862 = v12212;
                    v12863 = v12213;
                    v12864 = v12214;
                    v12865 = v12215;
                    v12866 = v12216;
                }
                else
                {
                    uint v12482 = select(inVolume12173, union12479, v12211);
                    uint v12483 = v12196 << 5u;
                    uint v12485 = 0u;
                    float v12486 = v12197;
                    float v12487 = v12198;
                    float v12488 = v12199;
                    float v12489 = v12200;
                    float v12490 = v12201;
                    float v12491 = v12202;
                    uint v12492 = v12203;
                    uint v12493 = v12204;
                    uint v12494 = v12205;
                    uint v12495 = v12206;
                    uint v12496 = v12207;
                    uint v12497 = v12208;
                    float v12498 = v12209;
                    uint v12499 = v12482;
                    uint v12500 = v12212;
                    uint v12501 = v12213;
                    uint v12502 = v12214;
                    uint v12503 = v12215;
                    uint v12504 = v12216;
                    uint remaining12484 = union12479;

                    float v12789, v12790, v12791;
                    uint v12792, v12793, v12794, v12795, v12797, v12798;
                    uint v12799, v12803, v12804;
                    float v12810;
                    uint v12815;
                    float v12818, v12822, v12825;
                    uint v12830, v12835;
                    [loop] while (true)
                    {
                        uint v12535 = uint(firstbitlow(remaining12484));
                        uint v12536 = v12535 + v12483;
                        uint v12538 = v12536 * 9u;
                        uint v12540 = select(inVolume12173, ((v12536 << 1u) | 1u), v12499);
                        float4 v12542 = lightTable[min(v12540, 0x07ffffffu)];
                        float v12543 = v12542.x;
                        float v12544 = v12542.y;
                        float v12545 = v12542.z;
                        uint v12551 = select(useRecordBias, (recordDescriptor << 4u), 0u);
                        uint v12567;
                        float3 localPosition = toVolumeSpace(lightRecords, v12551, v12538,
                            float3(v12061, v12059, v12064), v12567);
                        float v12661 = localPosition.y;
                        float v12667 = localPosition.z;
                        float v12672 = localPosition.x;
                        uint v12697, v12698, v12699;

                        if (((v12567 >> 2u) & 1u) != 1u)
                        {
                            float v12689 = mad(v12672, v12672, mad(v12667, v12667, (v12661 * v12661)));
                            uint v12692 = select((1.0f > sqrt(v12689)), 0x3f800000u, 0u);
                            uint v12693 = select(inVolume12173, v12692, v12501);
                            uint v12694 = select(inVolume12173, v12692, v12503);
                            uint v12695 = select(inVolume12173, v12692, v12504);
                            v12697 = v12693;
                            v12698 = v12694;
                            v12699 = v12695;
                        }
                        else
                        {
                            uint v12676 = select((abs(v12672) < 1.0f), 0x3f800000u, 0u);
                            uint v12677 = select(inVolume12173, v12676, v12504);
                            uint v12680 = select((abs(v12661) < 1.0f), 0x3f800000u, 0u);
                            uint v12681 = select(inVolume12173, v12680, v12503);
                            uint v12684 = select((abs(v12667) < 1.0f), 0x3f800000u, 0u);
                            uint v12685 = select(inVolume12173, v12684, v12501);
                            v12697 = v12685;
                            v12698 = v12681;
                            v12699 = v12677;
                        }
                        uint v12701 = select(inVolume12173, asuint(v12543), v12499);
                        uint v12703 = select(inVolume12173, asuint(v12545), v12500);
                        float v12706 = asfloat(v12699);
                        float v12709 = asfloat(v12698);
                        float v12711 = asfloat(v12697);
                        float v12712 = ((0.003921569f * v12706) * v12709) * v12711;
                        uint v12715 = min(((((v12538 + 1447u) << 4u) + v12551) | 12u), 0x7fffffc0u);
                        float v12724 = float(((v12567 >> 8u) & 31u));
                        float v12725 = select(inVolume12173, v12724, asfloat(v12502));
                        float v12727 = v12712 * float((lightRecords.Load(v12715) & 255u));
                        float v12728 = select(inVolume12173, v12727, v12711);
                        float v12730 = asfloat(v12701);
                        float v12731 = v12727 * v12730;
                        float v12732 = select(inVolume12173, v12731, v12730);
                        float v12733 = v12727 * v12544;
                        float v12734 = asfloat(v12703);
                        float v12735 = v12728 * v12734;
                        float v12736 = select(inVolume12173, v12735, v12734);

                        uint v12796, v12800;
                        if ((v12567 & 3u) == 0u)
                        {
                            uint v12783 = select(inVolume12173, 0u, v12698);
                            uint v12784 = select(inVolume12173, 0u, v12699);
                            uint v12785 = asuint(v12732);
                            uint v12786 = asuint(v12733);
                            uint v12787 = asuint(v12736);
                            v12789 = v12489;
                            v12790 = v12490;
                            v12791 = v12491;
                            v12792 = v12492;
                            v12793 = v12493;
                            v12794 = v12494;
                            v12795 = v12785;
                            v12796 = v12786;
                            v12797 = v12787;
                            v12798 = v12783;
                            v12799 = v12784;
                            v12800 = 0u;
                        }
                        else
                        {
                            float v12738 = 1.0f - v12727;
                            precise float v12742 = 0.0f - v12498;
                            precise float v12744 = 0.0f - asfloat(v12495);
                            float v12745 = asfloat(v12494);
                            float v12747 = select(inVolume12173, (v12738 * v12745), v12745);
                            uint v12748 = asuint(v12747);
                            float v12749 = asfloat(v12493);
                            float v12751 = select(inVolume12173, (v12738 * v12749), v12749);
                            uint v12752 = asuint(v12751);
                            float v12753 = asfloat(v12492);
                            float v12755 = select(inVolume12173, (v12738 * v12753), v12753);
                            uint v12756 = asuint(v12755);
                            precise float v12758 = 0.0f - asfloat(v12497);
                            float v12759 = -v12727;
                            float v12761 = select(inVolume12173, mad(v12759, v12489, v12489), v12489);
                            float v12763 = select(inVolume12173, mad(v12759, v12490, v12490), v12490);
                            float v12765 = select(inVolume12173, mad(v12759, v12491, v12491), v12491);
                            float v12767 = select(inVolume12173, ((v12731 - v12486) * v12727), v12730);
                            uint v12768 = asuint(v12767);
                            uint v12770 = asuint(((v12733 - v12488) * v12727));
                            float v12772 = select(inVolume12173, ((v12735 - v12487) * v12727), v12734);
                            uint v12773 = asuint(v12772);
                            float v12775 = select(inVolume12173, (v12742 * v12727), v12709);
                            uint v12776 = asuint(v12775);
                            float v12778 = select(inVolume12173, (v12744 * v12727), v12706);
                            uint v12779 = asuint(v12778);
                            uint v12781 = asuint((v12758 * v12727));
                            v12789 = v12761;
                            v12790 = v12763;
                            v12791 = v12765;
                            v12792 = v12756;
                            v12793 = v12752;
                            v12794 = v12748;
                            v12795 = v12768;
                            v12796 = v12770;
                            v12797 = v12773;
                            v12798 = v12776;
                            v12799 = v12779;
                            v12800 = v12781;
                        }
                        uint v12802 = 1u << (v12535 & 31u);
                        v12803 = asuint(v12725);
                        v12804 = asuint(v12728);
                        float v12805 = asfloat(v12496);
                        v12810 = select(inVolume12173, (v12498 + asfloat(v12798)), v12498);
                        float v12811 = asfloat(v12495);
                        float v12814 = select(inVolume12173, (v12811 + asfloat(v12799)), v12811);
                        v12815 = asuint(v12814);
                        v12818 = select(inVolume12173, (v12487 + asfloat(v12797)), v12487);
                        v12822 = select(inVolume12173, (v12488 + asfloat(v12796)), v12488);
                        v12825 = select(inVolume12173, (v12486 + asfloat(v12795)), v12486);
                        float v12827 = asfloat(v12497);
                        float v12829 = select(inVolume12173, (asfloat(v12800) + v12827), v12827);
                        v12830 = asuint(v12829);
                        float v12832 = mad((0.032258064f * (-1.0f + v12805)), v12724, (1.0f - v12805));
                        float v12834 = select(inVolume12173, mad(v12832, v12727, v12805), v12805);
                        v12835 = asuint(v12834);
                        uint v12836 = v12485 + 1u;
                        bool v12838 = or((remaining12484 == v12802), (v12836 >= 4096u));
                        if (v12838) break;
                        uint v12840 = v12802 ^ remaining12484;
                        uint v12841 = select(inVolume12173, v12840, v12795);
                        v12485 = v12836;
                        v12486 = v12825;
                        v12487 = v12818;
                        v12488 = v12822;
                        v12489 = v12789;
                        v12490 = v12790;
                        v12491 = v12791;
                        v12492 = v12792;
                        v12493 = v12793;
                        v12494 = v12794;
                        v12495 = v12815;
                        v12496 = v12835;
                        v12497 = v12830;
                        v12498 = v12810;
                        v12499 = v12841;
                        v12500 = v12797;
                        v12501 = v12804;
                        v12502 = v12803;
                        v12503 = v12798;
                        v12504 = v12799;
                        remaining12484 = v12840;
                    }
                    uint v12843 = select(inVolume12173, 0u, v12210);
                    v12847 = v12825;
                    v12848 = v12818;
                    v12849 = v12822;
                    v12850 = v12789;
                    v12851 = v12790;
                    v12852 = v12791;
                    v12853 = v12792;
                    v12854 = v12793;
                    v12855 = v12794;
                    v12856 = v12815;
                    v12857 = v12835;
                    v12858 = v12830;
                    v12859 = v12810;
                    v12860 = v12843;
                    v12861 = v12795;
                    v12862 = v12797;
                    v12863 = v12804;
                    v12864 = v12803;
                    v12865 = v12798;
                    v12866 = v12799;
                }
                uint v12867 = v12196 + 1u;
                if (v12867 == 2u) break;
                v12196 = v12867;
                v12197 = v12847;
                v12198 = v12848;
                v12199 = v12849;
                v12200 = v12850;
                v12201 = v12851;
                v12202 = v12852;
                v12203 = v12853;
                v12204 = v12854;
                v12205 = v12855;
                v12206 = v12856;
                v12207 = v12857;
                v12208 = v12858;
                v12209 = v12859;
                v12210 = v12860;
                v12211 = v12861;
                v12212 = v12862;
                v12213 = v12863;
                v12214 = v12864;
                v12215 = v12865;
                v12216 = v12866;
            }
            uint v12870 = select(inVolume12173, v12192, v12126);
            v12874 = v12847;
            v12875 = v12848;
            v12876 = v12849;
            v12877 = v12850;
            v12878 = v12851;
            v12879 = v12852;
            v12880 = v12853;
            v12881 = v12854;
            v12882 = v12855;
            v12883 = v12856;
            v12884 = v12857;
            v12885 = v12858;
            v12886 = v12859;
            v12887 = v12189;
            v12888 = v12191;
            v12889 = v12870;
            v12890 = v12860;
            v12891 = v12861;
            v12892 = v12862;
            v12893 = v12863;
            v12894 = v12864;
        }
    }
    float v12895 = asfloat(v12885);
    bool v12896 = 0.0f < v12895;
    bool v12899 = and(nearHit, select(v926, v1980, (!inactive)));
    bool v12901 = and(needsUpdate, select(v11391, false, v12899));
    bool v12903 = and(v11539, select(v11387, false, v12901));
    float v12904 = rcp(v12895);
    float v12905 = asfloat(v12883);
    precise float v12906 = v12904 * v12905;
    uint v12910 = asuint(select((v12905 == 0.0f), 0.0f, v12906));
    precise float v12911 = v12904 * v12886;
    float v12914 = select(v12903, select((v12886 == 0.0f), 0.0f, v12911), v12886);
    uint v12915 = asuint(v12914);
    uint v12917 = select(v12903, select(v12896, v12910, v12883), v12885);
    uint v12919 = select(v12903, select(v12896, v12915, 0x3f800000u), v12883);
    float v12920 = select(v12903, 0.0f, asfloat(v12887));
    bool v12924 = and(v926, (!v769));
    bool v12927 = or(v11391, select(nearHit, or(v12924, inactive), true));
    bool v12929 = or(v11387, select(needsUpdate, v12927, true));
    bool v12931 = select(and((0.0f == asfloat(v12884)), v11539), v12929, true);

    float v13201, v13202, v13203, v13204;
    uint v13205, v13206, v13207, v13208, v13209, v13210;
    uint v13211, v13212, v13213, v13214, v13215;
    float v13216;
    uint v13217, v13218, v13219, v13220, v13221, v13222;
    uint v13223;
    if (v12931)
    {
        uint v13195 = asuint(v12059);
        uint v13196 = asuint(v12061);
        uint v13197 = asuint(v12064);
        uint v13198 = select(v12903, 0u, v12915);
        uint v13199 = select(v12903, 0u, v12888);
        v13201 = v11738;
        v13202 = v11862;
        v13203 = v11864;
        v13204 = v11867;
        v13205 = v12880;
        v13206 = v12881;
        v13207 = v12882;
        v13208 = v11943;
        v13209 = v12919;
        v13210 = v13196;
        v13211 = v13195;
        v13212 = v13197;
        v13213 = v12884;
        v13214 = v12917;
        v13215 = v13198;
        v13216 = v12920;
        v13217 = v13199;
        v13218 = v12889;
        v13219 = v12890;
        v13220 = v12891;
        v13221 = v12892;
        v13222 = v12893;
        v13223 = v12894;
    }
    else
    {
        float4 v12933 = constants1[33u];
        float4 v12938 = constants1[34u];
        float4 v12943 = constants1[35u];
        float v12954 = mad(v12933.z, v12064, mad(v12933.y, v12059, (v12933.x * v12061)));
        float v12955 = mad(v12938.z, v12064, mad(v12938.y, v12059, (v12938.x * v12061)));
        float v12956 = mad(v12943.z, v12064, mad(v12943.y, v12059, (v12943.x * v12061)));
        float v12957 = v12933.w + v12954;
        float v12958 = v12938.w + v12955;
        float v12959 = v12943.w + v12956;
        float v12960 = mad(v12957, 2.0f, -1.0f);
        float v12962 = mad(v12958, 2.0f, -1.0f);
        bool v12964 = abs(v12960) > 1.0f;
        bool v12966 = abs(v12962) > 1.0f;
        bool v12971 = select(v926, select(v3346, false, v769), (!v3346));
        bool v12972 = select(v11348, v12971, select(v926, v769, true));
        bool v12974 = and(or(v12966, v12964), v12972);
        float v12975 = select(v12974, 0.0f, v12957);
        uint v12976 = select(v12974, 0x3f800000u, (0x7fffffffu & asuint(v12960)));
        float v12977 = select(v12974, 0.0f, v12958);
        float v12978 = select(v12974, 0.0f, v12956);

        uint v12997;
        float v12998, v12999, v13000;
        if (or(v12966, or(v12964, v12924)))
        {
            v12997 = v12976;
            v12998 = v12975;
            v12999 = v12977;
            v13000 = v12978;
        }
        else
        {
            float v12986 = max(asfloat(v12976), asfloat((0x7fffffffu & asuint(v12962))));
            uint v12990 = asuint(saturate((10.0f * (-0.9f + v12986))));
            float4 v12991 = image20.SampleLevel(filter2, float2(v12975, v12977), 1.0f);
            float v12992 = v12991.x;
            float v12993 = v12991.y;
            float v12994 = v12991.z;
            v12997 = v12990;
            v12998 = v12992;
            v12999 = v12993;
            v13000 = v12994;
        }
        float v13009 = min(v13000, max(0.0f, mad(v12999, v12959, (-v12998))));
        precise float v13010 = 0.25f * log2((0.000125f * v11738));
        uint4 v13012 = roots[2u];
        float3 v13022 = asfloat(probeData.Load3((1996u + ((v13012.y >> 24u) & 12u))));
        float4 v13026 = constants0[134u];
        float4 v13028 = constants0[148u];
        float4 v13031 = constants0[161u];
        float4 v13033 = constants0[162u];
        uint4 v13035 = asuint(constants1[3u]);
        bool v13037 = select(v926, v1980, true);
        float4 v13039 = constants0[68u];
        float4 v13043 = constants0[69u];
        float4 v13047 = ramp21.SampleLevel(filter2, exp2(v13010), 0.0f);
        float v13052 = mad(v13022.z, v12061, v13022.x);
        float v13053 = mad(v13022.z, v12059, v13022.y);
        float v13054 = mad(v13028.z, max(max(v12877, v12878), v12879), -1.0f);
        float v13056 = saturate((v13026.w * v11738));
        float v13057 = asfloat(v11943);
        float v13058 = v13031.z * v13057;
        float v13060 = v13033.w * asfloat(v12882);
        uint v13061 = asuint(v13060);
        float4 v13062 = layers13.SampleLevel(filter2, float3(v13052, v13053, 0.0f), 0.0f);
        uint v13066 = asuint(v13062.z);
        float4 v13067 = layers23.SampleLevel(filter2, float3(v13052, v13053, 0.0f), 0.0f);
        uint v13070 = asuint(v13067.y);
        uint v13072 = asuint(v13067.z);
        float v13073 = select(and(isinf(-2.0f), v13037), 2.0f, -2.0f);
        precise float v13076 = exp2((-1.442695f * v13009)) + v13039.y;
        float v13077 = saturate(v13076);
        float v13080 = asfloat(params1.Load((1224u + (v13012.y & 12u))));
        float v13086 = asfloat(params2.Load((240u + ((v13012.y >> 2u) & 12u))));
        float v13089 = saturate((v13054 * v13073)) * asfloat(v12917);
        float v13092 = v13033.w * asfloat(v12881);
        uint v13093 = asuint(v13092);
        uint v13095 = select(and((v13035.w == 0u), v13037), v12919, 0x3f800000u);
        float v13098 = mad((-v13089), v13089, 1.0f);
        float v13100 = mad((v13039.z - v13077), asfloat(v12997), v13077);
        float v13102 = v13033.w * asfloat(v12880);
        uint v13103 = asuint(v13102);
        float v13105 = mad((-(v11765 + v11765)), v13089, mad(v13089, v13089, 1.0f));
        float v13106 = v13100 * v13057;
        float v13111 = saturate((1.3333334f * (-0.25f + v13100)));
        float v13112 = v13043.y * v13106;
        uint v13113 = asuint(v13112);
        float v13115 = v11867 * v13111;
        float v13116 = v11864 * v13111;
        precise float v13117 = 1.5f * log2(v13105);
        float v13118 = v11862 * v13111;
        float v13122 = max(min(v13115, 0.0f), min(max(v13115, 0.0f), v13080));
        float v13126 = max(min(v13116, 0.0f), min(max(v13116, 0.0f), v13080));
        float v13131 = max(min(v13118, 0.0f), min(max(v13118, 0.0f), v13080));
        float v13132 = v13122 * v13057;
        float v13133 = v13126 * v13057;
        float v13134 = v13131 * v13057;
        precise float v13136 = v13098 * rcp(exp2(v13117));
        float v13139 = 0.07957747f * select((v13098 == 0.0f), 0.0f, v13136);
        uint v13140 = asuint(v13139);
        float v13146 = v13086 * ((v13043.z * v13106) * v13047.z);
        uint v13147 = asuint(v13146);
        float v13159 = exposure * (0.88622755f * (v13067.x - v13062.x));
        float v13160 = exposure * (0.88622755f * (v13067.y - v13062.y));
        float v13162 = exposure * (0.88622755f * (v13067.z - v13062.z));
        float v13163 = mad(v13159, v13056, (exposure * (0.88622755f * v13062.x)));
        float v13164 = mad(v13160, v13056, (exposure * (0.88622755f * v13062.y)));
        uint v13165 = asuint(v13164);
        float v13166 = mad(v13162, v13056, (exposure * (0.88622755f * v13062.z)));
        uint v13167 = asuint(v13166);
        float v13168 = asfloat(v12919);
        float v13172 = (v13163 * v13168) * v13058;
        float v13173 = (v13164 * v13168) * v13058;
        uint v13174 = asuint(v13173);
        float v13175 = (v13166 * v13168) * v13058;
        uint v13176 = asuint(v13175);
        float v13177 = mad((v13086 * ((v13043.x * v13106) * v13047.x)), v13139, v13172);
        uint v13178 = asuint(v13177);
        float v13180 = mad((v13086 * (v13112 * v13047.y)), v13139, v13173);
        uint v13181 = asuint(v13180);
        float v13184 = mad(v13146, v13139, v13175);
        float v13188 = asfloat(v13095);
        float v13189 = mad(v13132, v13188, mad(v13177, v12877, (v13060 * v13172)));
        uint v13190 = asuint(v13189);
        float v13191 = mad(v13133, v13188, mad(v13180, v12878, (v13092 * v13173)));
        float v13192 = mad(v13134, v13188, mad(v13184, v12879, (v13102 * v13175)));
        uint v13193 = asuint(v13192);
        v13201 = v13184;
        v13202 = v13134;
        v13203 = v13133;
        v13204 = v13132;
        v13205 = v13103;
        v13206 = v13093;
        v13207 = v13061;
        v13208 = v13140;
        v13209 = v13176;
        v13210 = v13178;
        v13211 = v13181;
        v13212 = v13147;
        v13213 = v13095;
        v13214 = v13174;
        v13215 = v13193;
        v13216 = v13191;
        v13217 = v13190;
        v13218 = v13165;
        v13219 = v13167;
        v13220 = v13066;
        v13221 = v13070;
        v13222 = v13072;
        v13223 = v13113;
    }
    float v13224 = -1.442695f * v11728;
    float v13232 = exp2((v13224 * v12874));
    float v13233 = select(v12903, v13232, v13201);
    float v13234 = exp2((v13224 * v12876));
    float v13235 = select(v12903, v13234, v12874);
    float v13236 = exp2((v13224 * v12875));
    float v13237 = select(v12903, v13236, v11728);
    float v13239 = rcp(max(1e-06f, v12876));
    float v13240 = select(v12903, v13239, v12879);
    precise float v13241 = 1.0f - v13234;
    precise float v13242 = 1.0f - v13236;
    float v13243 = rcp(max(1e-06f, v12875));
    float v13244 = select(v12903, v13243, v13202);
    precise float v13245 = 1.0f - v13232;
    float v13247 = v13242 * asfloat(v13215);
    float v13248 = select(v12903, v13247, v13204);
    float v13249 = v13241 * v13216;
    float v13250 = select(v12903, v13249, v13203);
    float v13252 = select(v12903, (-200.0f + (v11536 - v11538)), v12878);
    float v13253 = asfloat(v13217);
    float v13256 = select(v12903, (v13247 * v13243), v11536);
    float v13257 = (v13245 * v13253) * rcp(max(1e-06f, v12874));
    float v13258 = select(v12903, v13257, v12876);
    float v13260 = select(v12903, (v13249 * v13239), v12875);
    float v13262 = select(v12903, (200.0f + v11538), v12877);
    bool v13263 = 0.0f < v13252;
    bool v13264 = and(v13263, v11539);
    bool v13265 = select(v13264, v12929, true);
    uint v13276 = uint(anyInProbe(wave, 44u, (!v13265)));

    float v14764, v14765, v14766, v14767;
    uint v14768, v14769;
    float v14770, v14771, v14772;
    uint v14773;
    float v14774;
    uint v14775, v14776, v14777, v14778, v14779, v14780;
    uint v14781, v14782, v14783, v14784, v14785, v14786;
    uint v14787, v14788, v14789, v14790, v14791, v14792;
    uint v14793, v14794, v14795;
    if (v13276 == 0u)
    {
        uint v14751 = asuint(v11830);
        uint v14752 = asuint(v12081);
        uint v14753 = asuint(v13233);
        uint v14754 = asuint(v13240);
        uint v14755 = asuint(v13244);
        uint v14756 = asuint(v13248);
        uint v14757 = asuint(v13250);
        uint v14758 = asuint(v13252);
        uint v14759 = asuint(v13256);
        uint v14760 = asuint(v13258);
        uint v14761 = asuint(v13260);
        uint v14762 = asuint(v13262);
        v14764 = v11563;
        v14765 = v11765;
        v14766 = v11556;
        v14767 = v11560;
        v14768 = v11533;
        v14769 = v14759;
        v14770 = v11718;
        v14771 = v13237;
        v14772 = v13235;
        v14773 = v14753;
        v14774 = v11824;
        v14775 = v14761;
        v14776 = v14760;
        v14777 = v14751;
        v14778 = v14752;
        v14779 = v14762;
        v14780 = v14758;
        v14781 = v14754;
        v14782 = v14755;
        v14783 = v14757;
        v14784 = v14756;
        v14785 = v13205;
        v14786 = v13206;
        v14787 = v13207;
        v14788 = v13208;
        v14789 = v13209;
        v14790 = v13210;
        v14791 = v13211;
        v14792 = v13212;
        v14793 = v13213;
        v14794 = v13214;
        v14795 = v13215;
    }
    else
    {
        bool v13279 = and(v13263, v12903);
        float v13282 = min(v13252, max(0.01f, (v11718 - v13262)));
        float v13283 = select(v13279, v13282, v11538);
        float v13286 = saturate((v11713.x * v13262));
        float v13287 = select(v13279, v13286, v13262);
        float v13288 = min(mad(0.5f, v13282, v13262), v11718);
        float v13289 = mad(v13288, v426, v11556);
        float v13290 = select(v13279, v13289, v11556);
        float v13291 = mad(v13288, v424, v11560);
        float v13292 = select(v13279, v13291, v11560);
        float v13293 = mad(v13288, v798, v11563);
        float v13294 = select(v13279, v13293, v11563);
        float v13295 = v13289 - v11445.y;
        float v13296 = v13291 - v11445.x;
        float v13297 = v11451.z + v13293;
        float v13300 = mad(v13297, v13297, mad(v13296, v13296, (v13295 * v13295)));
        float v13301 = sqrt(v13300);
        float v13303 = v11707.w * (v11707.z - v13286);
        float v13304 = v13301 - v11451.z;
        float v13306 = select(v13279, v13304, asfloat(v13210));
        bool v13307 = v11707.z > v13287;
        float v13310 = v11707.z * v13286;
        precise float v13312 = v13310 * rcp((v13303 + v13286));
        float v13315 = select(and(v13307, v13279), select((v13310 == 0.0f), 0.0f, v13312), v13287);
        bool v13316 = select(v13307, false, v13279);
        float v13320 = select(v13316, v11782, v13240);
        float v13321 = rcp(((1.000001f - v13315) - v13303));
        float v13322 = select(v13316, v13321, v13252);
        float v13324 = mad(((-1.0f + v13315) * v11782), v13321, 1.0f);
        float v13325 = select(v13316, v13324, v13315);
        precise float v13329 = log2(saturate((0.00025f * v13304))) * 0.5f;
        float v13333 = select(v13279, exp2(v13329), v13322);
        float4 v13336 = image16.SampleLevel(filter2, float2(v13333, select(v13279, 0.375f, v13320)), 0.0f);
        float v13340 = asfloat(select(v13279, 0x3e000000u, v13205));
        float4 v13341 = image16.SampleLevel(filter2, float2(v13333, v13340), 0.0f);
        float4 v13350 = image16.SampleLevel(filter2, float2(v13333, select(v13279, 0.625f, v13248)), 0.0f);
        float v13360 = select(v13279, 0.0f, v13248);
        float v13363 = mad(v11830, saturate(mad(v13301, v11713.y, v11713.z)), v11711.x);
        float v13364 = v13363 * mad(v11824, saturate(v13325), 1.0f);
        float v13365 = select(v13279, v13364, v13216);
        float v13367 = select(v13279, (v13336.z * v13364), v13325);
        float v13369 = select(v13279, (v13336.y * v13364), v13322);
        float v13371 = select(v13279, (v13336.x * v13364), v13320);
        float v13372 = asfloat(select(v13279, asuint(v13350.y), v13208));
        float v13374 = select(v13279, (v13372 * v13364), v11824);
        float v13375 = asfloat(select(v13279, asuint(v13350.x), v13207));
        float v13377 = select(v13279, (v13375 * v13364), v11830);
        float v13378 = select(v13279, 0.0f, v13244);
        float v13379 = select(v13279, 0.0f, v13250);
        float v13381 = max(max(v13371, v13369), v13367);
        float v13383 = select(v13279, v13381, asfloat(v13211));
        float v13384 = asfloat(select(v13279, asuint(v13350.z), v13209));
        float v13386 = select(v13279, (v13384 * v13364), v11718);
        float v13387 = asfloat(select(v13279, asuint(v13341.z), v13215));
        float v13389 = select(v13279, (v13387 * v13364), v13340);
        float v13390 = asfloat(select(v13279, asuint(v13341.y), v13214));
        float v13392 = select(v13279, (v13390 * v13364), v13375);
        float v13394 = select(v13279, (v13341.x * v13364), v13372);
        float v13396 = select(v13279, (v11826.x * v13381), v13384);
        bool v13398 = select((v11834 > v13294), v13265, true);

        float v13459, v13460, v13461, v13462, v13463, v13464;
        uint v13465, v13466, v13467;
        if (v13398)
        {
            uint v13454 = select(v13279, 0u, v13212);
            uint v13455 = select(v13279, 0x3f800000u, v13206);
            uint v13457 = select(v13279, asuint(v13341.x), v13213);
            v13459 = v13386;
            v13460 = v13374;
            v13461 = v13377;
            v13462 = v13378;
            v13463 = v13379;
            v13464 = v13360;
            v13465 = v13455;
            v13466 = v13454;
            v13467 = v13457;
        }
        else
        {
            float4 v13400 = constants0[33u];
            float4 v13403 = constants0[34u];
            float v13409 = mad((-v13400.y), v13290, (1.0f - v13403.y));
            float4 v13410 = image22.SampleLevel(filter0, float2(mad(v13400.x, v13292, v13403.x), v13409), 0.0f);
            float4 v13414 = constants0[167u];
            float4 v13416 = constants0[179u];
            float v13420 = v13410.x - v13294;
            precise float v13422 = v13420 * rcp((1e-07f + v13414.w));
            float v13425 = saturate(select((v13420 == 0.0f), 0.0f, v13422));
            float v13427 = v13425 * v13410.z;
            uint v13428 = asuint(v13427);
            bool v13430 = and((v13294 < (v13410.y - v13416.x)), select(v926, v1980, true));
            uint v13431 = select(v13430, 0u, 0x3f800000u);
            bool v13433 = select((0.0f < v13427), v12924, true);
            if (v13433)
            {
                v13459 = v13386;
                v13460 = v13374;
                v13461 = v13377;
                v13462 = 0.0f;
                v13463 = 0.0f;
                v13464 = 0.0f;
                v13465 = v13431;
                v13466 = 0u;
                v13467 = v13428;
            }
            else
            {
                float4 v13435 = constants0[51u];
                float4 v13439 = constants0[57u];
                float v13443 = v13435.z * v13427;
                float v13444 = v13435.y * v13427;
                float v13445 = v13435.x * v13427;
                float v13446 = mad(v13439.z, v13427, v13386);
                float v13447 = mad(v13439.y, v13427, v13374);
                float v13448 = mad(v13439.x, v13427, v13377);
                uint v13451 = asuint(max(max(v13445, v13444), v13443));
                v13459 = v13446;
                v13460 = v13447;
                v13461 = v13448;
                v13462 = v13445;
                v13463 = v13444;
                v13464 = v13443;
                v13465 = v13431;
                v13466 = v13451;
                v13467 = v13428;
            }
        }
        float4 v13468 = constants0[66u];
        float4 v13472 = constants0[67u];
        float v13479 = saturate(mad((-(v13306 - v13468.x)), v13468.y, 1.0f));
        float v13486 = saturate(mad((-(v13306 - v13472.x)), v13472.y, 1.0f));
        float v13489 = mad(v13472.z, ((v13486 * v13486) * v13486), (v13468.z * ((v13479 * v13479) * v13479)));
        float v13490 = select(v13279, v13489, v13387);
        float v13492 = v11954.y * v13489;
        float v13493 = select(v13279, v13492, v13253);
        float v13494 = v11954.z * v13489;
        float v13496 = select(v13279, v13494, asfloat(v13218));
        float v13498 = select(v13279, mad(v11954.x, v13489, v13462), v13462);
        float v13500 = select(v13279, mad(v11954.y, v13489, v13463), v13463);
        float v13502 = select(v13279, mad(v11954.z, v13489, v13464), v13464);
        float v13504 = select(v13279, mad(v11984.x, v13489, v13461), v13461);
        float v13506 = max(max((v11954.x * v13489), v13492), v13494);
        float v13507 = select(v13279, v13506, v13365);
        float v13509 = select(v13279, mad(v11984.y, v13489, v13460), v13460);
        float v13511 = select(v13279, mad(v11984.z, v13489, v13459), v13459);
        float v13512 = asfloat(v13466);
        bool v13513 = WaveActiveAnyTrue(v13279);

        float v13534, v13535;
        if (v13513)
        {
            float v13516 = -v13306;
            precise float v13517 = v13516 * v11946;
            float v13520 = select((v13516 == 0.0f), 0.0f, v13517) + 1.0f;
            float v13521 = saturate(v13520);
            float v13524 = mad(mad(v11958.z, v13521, v13292), v11961.x, 0.5f);
            float v13526 = mad(mad(v11958.w, v13521, v13290), v11961.x, 0.5f);
            float v13527 = select(v13279, v13526, asfloat(v13467));
            float4 v13528 = image24.SampleLevel(filter6, float2(select(v13279, v13524, v13390), v13527), 0.0f);
            float v13531 = select(v13279, (v13506 + v13512), v13512);
            float v13532 = select(v13279, v13528.x, v13390);
            v13534 = v13531;
            v13535 = v13532;
        }
        else
        {
            v13534 = v13512;
            v13535 = v13390;
        }
        bool v13538 = select((abs(v13535) > 0.0f), v13265, true);

        float v13557;
        uint v13558;
        if (v13538)
        {
            uint v13555 = select(v13279, 0u, v13467);
            v13557 = v13306;
            v13558 = v13555;
        }
        else
        {
            float4 v13543 = constants0[131u];
            float4 v13545 = constants0[169u];
            float v13548 = saturate(((v13306 - v11448.x) * v11448.z)) - (-0.05f + v13543.w);
            float v13551 = saturate(mad(-20.0f, v13548, 1.0f)) * v13535;
            uint v13553 = asuint((v13545.w * v13551));
            v13557 = v13551;
            v13558 = v13553;
        }
        uint v13559 = asuint(v13367);
        uint v13560 = asuint(v13369);
        uint v13561 = asuint(v13371);
        float v13563 = asfloat(v13558);
        float v13567 = v179.x + v13292;
        float v13568 = select(v13279, v13567, v13292);
        float v13569 = v179.y + v13290;
        float v13570 = select(v13279, v13569, v13290);
        float v13571 = v179.z + v13294;
        float v13572 = select(v13279, v13571, v12081);
        float v13573 = max((v12072.x * v13563), (v12072.y * v13563));
        precise float v13575 = v13569 * v12087;
        precise float v13578 = v13567 * v12087;
        precise float v13581 = v13571 * v12087;
        float v13584 = v13534 + max(v13573, (v12072.z * v13563));
        float v13586 = select(v13279, mad(v12076.z, v13563, v13511), v13511);
        float v13587 = mad(select((v13569 == 0.0f), 0.0f, v13575), 0.5f, 0.5f);
        float v13589 = select(v13279, saturate(v13587), v13490);
        uint v13590 = asuint(v13589);
        float v13591 = mad(select((v13567 == 0.0f), 0.0f, v13578), 0.5f, 0.5f);
        float v13593 = select(v13279, saturate(v13591), v13535);
        uint v13594 = asuint(v13593);
        float v13595 = mad(select((v13571 == 0.0f), 0.0f, v13581), 0.5f, 0.5f);
        float v13597 = select(v13279, saturate(v13595), v13507);
        uint v13598 = asuint(v13597);
        float v13599 = v13584 + v13383;
        float v13600 = select(v13279, v13599, v13557);
        uint v13601 = asuint(v13600);
        float v13603 = select(v13279, mad(v11826.y, v13584, v13396), v13396);
        uint v13604 = asuint(v13603);
        bool v13605 = 0.0f < v13589;
        bool v13606 = 0.0f < v13593;
        bool v13607 = 0.0f < v13597;
        uint v13608 = select(v13279, 0u, asuint(v13383));
        float v13610 = select(v13279, mad(v12076.y, v13563, v13509), v13509);
        float v13612 = select(v13279, mad(v12076.x, v13563, v13504), v13504);
        float v13614 = select(v13279, mad(v12072.z, v13563, v13502), v13502);
        uint v13615 = asuint(v13614);
        float v13617 = select(v13279, mad(v12072.y, v13563, v13500), v13500);
        uint v13618 = asuint(v13617);
        float v13620 = select(v13279, mad(v12072.x, v13563, v13498), v13498);
        uint v13621 = asuint(v13620);
        float v13622 = select(v13279, v13599, v13534);
        bool v13625 = and(v13607, and(v13606, and(v13605, v13264)));
        bool v13638 = 1.0f > v13597;
        bool v13637 = 1.0f > v13589;
        bool v13636 = 1.0f > v13593;
        bool v13644 = and(v13636, v13625);
        bool v13645 = and(v13637, v13644);
        bool v13646 = and(v13638, v13645);
        bool v13647 = select(v13646, v12929, true);
        bool v13648 = !v13647;
        uint bounds13633 = votePair(wave, 48u, (!select(v13625, v12929, true)), v13648);

        float v14362, v14363, v14364;
        uint v14365, v14366, v14367, v14368, v14369, v14370;
        uint v14371, v14372, v14373;
        float v14374;
        uint v14375, v14376, v14377;
        if ((bounds13633 & 1u) == 0u)
        {
            v14362 = v13586;
            v14363 = v13610;
            v14364 = v13612;
            v14365 = v13559;
            v14366 = v13560;
            v14367 = v13561;
            v14368 = v13621;
            v14369 = v13618;
            v14370 = v13615;
            v14371 = v13604;
            v14372 = v13601;
            v14373 = v13608;
            v14374 = v13622;
            v14375 = v13558;
            v14376 = v13594;
            v14377 = v13590;
        }
        else
        {
            bool v13641 = and(v13607, and(v13606, and(v13605, v13279)));
            uint v13642 = select(v13641, 0u, v13608);
            float v13643 = select(v13641, v13600, v13622);
            if ((bounds13633 & 2u) == 0u)
            {
                v14362 = v13586;
                v14363 = v13610;
                v14364 = v13612;
                v14365 = v13559;
                v14366 = v13560;
                v14367 = v13561;
                v14368 = v13621;
                v14369 = v13618;
                v14370 = v13615;
                v14371 = v13604;
                v14372 = v13601;
                v14373 = v13642;
                v14374 = v13643;
                v14375 = v13558;
                v14376 = v13594;
                v14377 = v13590;
            }
            else
            {
                // Test the two mask slices for this cell in increasing bit order.
                uint v13657 = asuint(v13493);
                bool inSecondVolume13660 = and(v13638, and(v13637, and(v13636, v13641)));
                float v13664 = v12069.x + -1.0f;
                float v13671 = min(v13664, float(uint((v12069.x * v13593))));
                float v13672 = min(v13664, float(uint((v12069.x * v13589))));
                float v13673 = min(v13664, float(uint((v12069.x * v13597))));
                uint v13676 = select(inSecondVolume13660, uint(v13671), v13558);
                uint v13678 = select(inSecondVolume13660, uint(v13672), v13594);
                uint v13679 = uint((v13673 * 2.0f));
                uint v13680 = select(inSecondVolume13660, 0u, v13642);
                float v13681 = select(inSecondVolume13660, v13600, v13643);
                uint v13683 = 0u;
                float v13684 = v13586;
                float v13685 = v13610;
                float v13686 = v13612;
                uint v13687 = v13559;
                uint v13688 = v13560;
                uint v13689 = v13561;
                uint v13690 = v13621;
                uint v13691 = v13618;
                uint v13692 = v13615;
                uint v13693 = v13604;
                uint v13694 = v13601;
                uint v13695 = v13680;
                float v13696 = v13681;
                uint v13697 = v13657;
                float v13698 = v13496;
                uint v13699 = v13219;
                uint v13700 = v13220;
                uint v13701 = v13221;
                uint v13702 = v13222;
                uint v13703 = v13223;

                float v14335, v14336, v14337;
                uint v14338, v14339, v14340, v14341, v14342, v14343;
                uint v14344, v14345, v14346;
                float v14347;
                [loop] while (true)
                {
                    uint v13705 = select(inSecondVolume13660, (v13683 + v13679), v13598);
                    uint4 v13706 = lightMasks.Load(int4(v13676, v13678, v13705, 0u));
                    uint union13966 = combinedMask(wave, 56u, v13683, select(inSecondVolume13660, v13706.x, 0u));

                    uint v14348;
                    float v14349;
                    uint v14350, v14351, v14352, v14353, v14354;
                    if (union13966 == 0u)
                    {
                        v14335 = v13684;
                        v14336 = v13685;
                        v14337 = v13686;
                        v14338 = v13687;
                        v14339 = v13688;
                        v14340 = v13689;
                        v14341 = v13690;
                        v14342 = v13691;
                        v14343 = v13692;
                        v14344 = v13693;
                        v14345 = v13694;
                        v14346 = v13695;
                        v14347 = v13696;
                        v14348 = v13697;
                        v14349 = v13698;
                        v14350 = v13699;
                        v14351 = v13700;
                        v14352 = v13701;
                        v14353 = v13702;
                        v14354 = v13703;
                    }
                    else
                    {
                        uint v13969 = select(inSecondVolume13660, union13966, v13697);
                        uint v13970 = v13683 << 5u;
                        uint v13972 = 0u;
                        float v13973 = v13684;
                        float v13974 = v13685;
                        float v13975 = v13686;
                        uint v13976 = v13687;
                        uint v13977 = v13688;
                        uint v13978 = v13689;
                        uint v13979 = v13690;
                        uint v13980 = v13691;
                        uint v13981 = v13692;
                        uint v13982 = v13693;
                        uint v13983 = v13694;
                        uint v13984 = v13695;
                        float v13985 = v13696;
                        uint v13986 = v13969;
                        float v13987 = v13698;
                        uint v13988 = v13699;
                        uint v13989 = v13700;
                        uint v13990 = v13701;
                        uint v13991 = v13702;
                        uint v13992 = v13703;
                        uint remaining13971 = union13966;

                        uint v14184, v14281, v14282, v14283, v14284, v14285;
                        uint v14286, v14287;
                        float v14288;
                        uint v14289, v14290, v14291, v14292;
                        float v14301;
                        uint v14306;
                        float v14309, v14312, v14315;
                        uint v14320, v14325;
                        [loop] while (true)
                        {
                            uint v14021 = uint(firstbitlow(remaining13971));
                            uint v14022 = v14021 + v13970;
                            uint v14024 = v14022 * 9u;
                            uint v14026 = select(inSecondVolume13660, ((v14022 << 1u) | 1u), v13986);
                            float4 v14028 = lightTable[min(v14026, 0x07ffffffu)];
                            float v14029 = v14028.x;
                            float v14031 = select(inSecondVolume13660, v14028.y, v13987);
                            float v14032 = v14028.z;
                            uint v14037 = select(useRecordBias, (recordDescriptor << 4u), 0u);
                            uint v14053;
                            float3 localPosition = toVolumeSpace(lightRecords, v14037, v14024,
                                float3(v13568, v13570, v13572), v14053);
                            float v14148 = localPosition.y;
                            float v14154 = localPosition.z;
                            float v14159 = localPosition.x;
                            uint v14185, v14186;

                            if (((v14053 >> 2u) & 1u) != 1u)
                            {
                                float v14176 = mad(v14159, v14159, mad(v14154, v14154, (v14148 * v14148)));
                                uint v14179 = select((1.0f > sqrt(v14176)), 0x3f800000u, 0u);
                                uint v14180 = select(inSecondVolume13660, v14179, v13989);
                                uint v14181 = select(inSecondVolume13660, v14179, v13990);
                                uint v14182 = select(inSecondVolume13660, v14179, v13991);
                                v14184 = v14180;
                                v14185 = v14181;
                                v14186 = v14182;
                            }
                            else
                            {
                                uint v14163 = select((abs(v14159) < 1.0f), 0x3f800000u, 0u);
                                uint v14164 = select(inSecondVolume13660, v14163, v13991);
                                uint v14167 = select((abs(v14148) < 1.0f), 0x3f800000u, 0u);
                                uint v14168 = select(inSecondVolume13660, v14167, v13990);
                                uint v14171 = select((abs(v14154) < 1.0f), 0x3f800000u, 0u);
                                uint v14172 = select(inSecondVolume13660, v14171, v13989);
                                v14184 = v14172;
                                v14185 = v14168;
                                v14186 = v14164;
                            }
                            uint v14188 = select(inSecondVolume13660, asuint(v14029), v13986);
                            uint v14190 = select(inSecondVolume13660, asuint(v14032), v13988);
                            float v14192 = asfloat(v14186);
                            float v14195 = asfloat(v14185);
                            float v14198 = ((0.003921569f * v14192) * v14195) * asfloat(v14184);
                            uint v14201 = min(((((v14024 + 1447u) << 4u) + v14037) | 12u), 0x7fffffc0u);
                            uint v14209 = (v14053 >> 8u) & 31u;
                            float v14211 = v14198 * float((lightRecords.Load(v14201) & 255u));
                            float v14213 = asfloat(v14190);
                            float v14214 = v14211 * v14213;
                            float v14215 = select(inSecondVolume13660, v14214, v14213);
                            float v14216 = v14211 * v14031;
                            float v14217 = select(inSecondVolume13660, v14216, v13987);
                            float v14218 = asfloat(v14188);
                            float v14219 = v14211 * v14218;
                            float v14220 = select(inSecondVolume13660, v14219, v14218);
                            if ((v14053 & 3u) == 0u)
                            {
                                uint v14275 = select(inSecondVolume13660, 0u, v14185);
                                uint v14276 = select(inSecondVolume13660, 0u, v14186);
                                uint v14277 = asuint(v14215);
                                uint v14278 = asuint(v14220);
                                uint v14279 = select(inSecondVolume13660, 0u, v13992);
                                v14281 = v13976;
                                v14282 = v13977;
                                v14283 = v13978;
                                v14284 = v13979;
                                v14285 = v13980;
                                v14286 = v13981;
                                v14287 = v14278;
                                v14288 = v14217;
                                v14289 = v14277;
                                v14290 = v14275;
                                v14291 = v14276;
                                v14292 = v14279;
                            }
                            else
                            {
                                float v14223 = 1.0f - v14211;
                                precise float v14227 = 0.0f - v13985;
                                precise float v14229 = 0.0f - asfloat(v13982);
                                float v14230 = asfloat(v13978);
                                float v14232 = select(inSecondVolume13660, (v14223 * v14230), v14230);
                                uint v14233 = asuint(v14232);
                                float v14234 = asfloat(v13977);
                                float v14236 = select(inSecondVolume13660, (v14223 * v14234), v14234);
                                uint v14237 = asuint(v14236);
                                float v14238 = asfloat(v13976);
                                float v14240 = select(inSecondVolume13660, (v14223 * v14238), v14238);
                                uint v14241 = asuint(v14240);
                                precise float v14243 = 0.0f - asfloat(v13983);
                                float v14244 = -v14211;
                                float v14245 = asfloat(v13979);
                                float v14247 = select(inSecondVolume13660, mad(v14244, v14245, v14245), v14245);
                                uint v14248 = asuint(v14247);
                                float v14249 = asfloat(v13980);
                                float v14251 = select(inSecondVolume13660, mad(v14244, v14249, v14249), v14249);
                                uint v14252 = asuint(v14251);
                                float v14253 = asfloat(v13981);
                                float v14255 = select(inSecondVolume13660, mad(v14244, v14253, v14253), v14253);
                                uint v14256 = asuint(v14255);
                                float v14258 = select(inSecondVolume13660, ((v14219 - v13975) * v14211), v14218);
                                uint v14259 = asuint(v14258);
                                float v14261 = select(inSecondVolume13660, ((v14216 - v13974) * v14211), v13987);
                                float v14263 = select(inSecondVolume13660, ((v14214 - v13973) * v14211), v14213);
                                uint v14264 = asuint(v14263);
                                float v14266 = select(inSecondVolume13660, (v14227 * v14211), v14192);
                                uint v14267 = asuint(v14266);
                                float v14269 = select(inSecondVolume13660, (v14229 * v14211), v14195);
                                uint v14270 = asuint(v14269);
                                float v14272 = select(inSecondVolume13660, (v14243 * v14211), asfloat(v13992));
                                uint v14273 = asuint(v14272);
                                v14281 = v14241;
                                v14282 = v14237;
                                v14283 = v14233;
                                v14284 = v14248;
                                v14285 = v14252;
                                v14286 = v14256;
                                v14287 = v14259;
                                v14288 = v14261;
                                v14289 = v14264;
                                v14290 = v14270;
                                v14291 = v14267;
                                v14292 = v14273;
                            }
                            uint v14294 = 1u << (v14021 & 31u);
                            float v14296 = asfloat(v13984);
                            v14301 = select(inSecondVolume13660, (v13985 + asfloat(v14291)), v13985);
                            float v14302 = asfloat(v13982);
                            float v14305 = select(inSecondVolume13660, (v14302 + asfloat(v14290)), v14302);
                            v14306 = asuint(v14305);
                            v14309 = select(inSecondVolume13660, (v13973 + asfloat(v14289)), v13973);
                            v14312 = select(inSecondVolume13660, (v13974 + v14288), v13974);
                            v14315 = select(inSecondVolume13660, (v13975 + asfloat(v14287)), v13975);
                            float v14317 = asfloat(v13983);
                            float v14319 = select(inSecondVolume13660, (asfloat(v14292) + v14317), v14317);
                            v14320 = asuint(v14319);
                            float v14322 = mad((0.032258064f * (-1.0f + v14296)), float(v14209), (1.0f - v14296));
                            float v14324 = select(inSecondVolume13660, mad(v14322, v14211, v14296), v14296);
                            v14325 = asuint(v14324);
                            uint v14326 = v13972 + 1u;
                            bool v14328 = or((remaining13971 == v14294), (v14326 >= 4096u));
                            if (v14328) break;
                            uint v14330 = v14294 ^ remaining13971;
                            uint v14331 = select(inSecondVolume13660, v14330, v14287);
                            v13972 = v14326;
                            v13973 = v14309;
                            v13974 = v14312;
                            v13975 = v14315;
                            v13976 = v14281;
                            v13977 = v14282;
                            v13978 = v14283;
                            v13979 = v14284;
                            v13980 = v14285;
                            v13981 = v14286;
                            v13982 = v14306;
                            v13983 = v14320;
                            v13984 = v14325;
                            v13985 = v14301;
                            v13986 = v14331;
                            v13987 = v14288;
                            v13988 = v14289;
                            v13989 = v14184;
                            v13990 = v14290;
                            v13991 = v14291;
                            v13992 = v14292;
                            remaining13971 = v14330;
                        }
                        v14335 = v14309;
                        v14336 = v14312;
                        v14337 = v14315;
                        v14338 = v14281;
                        v14339 = v14282;
                        v14340 = v14283;
                        v14341 = v14284;
                        v14342 = v14285;
                        v14343 = v14286;
                        v14344 = v14306;
                        v14345 = v14320;
                        v14346 = v14325;
                        v14347 = v14301;
                        v14348 = v14287;
                        v14349 = v14288;
                        v14350 = v14289;
                        v14351 = v14184;
                        v14352 = v14290;
                        v14353 = v14291;
                        v14354 = v14292;
                    }
                    uint v14355 = v13683 + 1u;
                    if (v14355 == 2u) break;
                    v13683 = v14355;
                    v13684 = v14335;
                    v13685 = v14336;
                    v13686 = v14337;
                    v13687 = v14338;
                    v13688 = v14339;
                    v13689 = v14340;
                    v13690 = v14341;
                    v13691 = v14342;
                    v13692 = v14343;
                    v13693 = v14344;
                    v13694 = v14345;
                    v13695 = v14346;
                    v13696 = v14347;
                    v13697 = v14348;
                    v13698 = v14349;
                    v13699 = v14350;
                    v13700 = v14351;
                    v13701 = v14352;
                    v13702 = v14353;
                    v13703 = v14354;
                }
                uint v14358 = select(inSecondVolume13660, v13679, v13590);
                v14362 = v14335;
                v14363 = v14336;
                v14364 = v14337;
                v14365 = v14338;
                v14366 = v14339;
                v14367 = v14340;
                v14368 = v14341;
                v14369 = v14342;
                v14370 = v14343;
                v14371 = v14344;
                v14372 = v14345;
                v14373 = v14346;
                v14374 = v14347;
                v14375 = v13676;
                v14376 = v13678;
                v14377 = v14358;
            }
        }
        float v14378 = asfloat(v14372);
        bool v14379 = 0.0f < v14378;
        float v14380 = rcp(v14378);
        float v14381 = asfloat(v14371);
        precise float v14382 = v14380 * v14381;
        float v14386 = select(v13279, select((v14381 == 0.0f), 0.0f, v14382), asfloat(v14375));
        uint v14387 = asuint(v14386);
        precise float v14388 = v14380 * v14374;
        float v14391 = select(v13279, select((v14374 == 0.0f), 0.0f, v14388), v14374);
        uint v14392 = asuint(v14391);
        uint v14394 = select(v13279, select(v14379, v14387, v14371), v14372);
        uint v14396 = select(v13279, select(v14379, v14392, 0x3f800000u), v14371);
        bool v14399 = select((0.0f == asfloat(v14373)), v13265, true);

        uint v14667;
        float v14668, v14669, v14670, v14671;
        uint v14672, v14673, v14674, v14675, v14676, v14677;
        uint v14678, v14679, v14680, v14681, v14682, v14683;
        if (v14399)
        {
            uint v14659 = asuint(v13294);
            uint v14660 = asuint(v13389);
            uint v14661 = asuint(v13392);
            uint v14662 = asuint(v13394);
            uint v14663 = select(v13279, 0u, v14392);
            uint v14664 = select(v13279, 0u, v14387);
            uint v14665 = select(v13279, 0u, v14376);
            v14667 = v14659;
            v14668 = v11765;
            v14669 = v13570;
            v14670 = v13568;
            v14671 = v13572;
            v14672 = v14365;
            v14673 = v14366;
            v14674 = v14367;
            v14675 = v14660;
            v14676 = v14661;
            v14677 = v14662;
            v14678 = v14394;
            v14679 = v14373;
            v14680 = v14663;
            v14681 = v14664;
            v14682 = v14665;
            v14683 = v14377;
        }
        else
        {
            float4 v14401 = constants1[33u];
            float4 v14406 = constants1[34u];
            float4 v14411 = constants1[35u];
            float v14422 = mad(v14401.z, v13572, mad(v14401.y, v13570, (v14401.x * v13568)));
            float v14423 = mad(v14406.z, v13572, mad(v14406.y, v13570, (v14406.x * v13568)));
            float v14424 = mad(v14411.z, v13572, mad(v14411.y, v13570, (v14411.x * v13568)));
            float v14425 = v14401.w + v14422;
            float v14426 = v14406.w + v14423;
            float v14427 = v14411.w + v14424;
            float v14428 = mad(v14425, 2.0f, -1.0f);
            float v14429 = mad(v14426, 2.0f, -1.0f);
            bool v14431 = abs(v14428) > 1.0f;
            bool v14433 = abs(v14429) > 1.0f;
            bool v14437 = select(v926, select(v3346, false, v769), (!v3346));
            bool v14438 = select(v11348, v14437, select(v926, v769, true));
            bool v14440 = and(or(v14433, v14431), v14438);
            float v14441 = select(v14440, 0.0f, v14426);
            float v14442 = select(v14440, 1.0f, v14425);
            float v14443 = select(v14440, 0.0f, v14424);
            float v14444 = select(v14440, 0.0f, v14428);

            float v14464, v14465, v14466, v14467;
            if (or(v14433, or(v14431, v12924)))
            {
                v14464 = v14442;
                v14465 = v14441;
                v14466 = v14443;
                v14467 = v14444;
            }
            else
            {
                float4 v14452 = image20.SampleLevel(filter2, float2(v14442, v14441), 1.0f);
                float v14453 = v14452.x;
                float v14454 = v14452.y;
                float v14455 = v14452.z;
                float v14458 = max(asfloat((0x7fffffffu & asuint(v14428))), asfloat((0x7fffffffu & asuint(v14429))));
                float v14461 = saturate((10.0f * (-0.9f + v14458)));
                v14464 = v14461;
                v14465 = v14453;
                v14466 = v14454;
                v14467 = v14455;
            }
            uint4 v14473 = roots[2u];
            float3 v14483 = asfloat(probeData.Load3((1996u + ((v14473.y >> 24u) & 12u))));
            float v14487 = mad(v14483.z, v13568, v14483.x);
            float v14488 = mad(v14483.z, v13570, v14483.y);
            float4 v14489 = layers23.SampleLevel(filter2, float3(v14487, v14488, 0.0f), 0.0f);
            float4 v14493 = layers13.SampleLevel(filter2, float3(v14487, v14488, 0.0f), 0.0f);
            precise float v14497 = 0.25f * log2((0.000125f * v13294));
            bool v14500 = select(v926, v1980, true);
            float4 v14502 = ramp21.SampleLevel(filter2, exp2(v14497), 0.0f);
            float v14506 = asfloat(v14368);
            float v14507 = asfloat(v14369);
            float v14508 = asfloat(v14370);
            float4 v14511 = constants0[134u];
            float4 v14513 = constants0[148u];
            float4 v14515 = constants0[68u];
            uint4 v14518 = asuint(constants1[3u]);
            float4 v14520 = constants0[162u];
            float4 v14522 = constants0[161u];
            float4 v14524 = constants0[69u];
            float v14529 = saturate((v14511.w * v13294));
            float v14530 = mad(v14513.z, max(max(v14506, v14507), v14508), -1.0f);
            float v14531 = select(and(isinf(-2.0f), v14500), 2.0f, -2.0f);
            float v14536 = saturate((v14530 * v14531)) * asfloat(v14394);
            float v14537 = min(v14467, max(0.0f, mad(v14466, v14427, (-v14465))));
            float v14542 = v14520.w * asfloat(v14367);
            uint v14543 = asuint(v14542);
            float v14549 = mad((-(v11765 + v11765)), v14536, mad(v14536, v14536, 1.0f));
            float v14553 = asfloat(params1.Load((1224u + (v14473.y & 12u))));
            float v14558 = asfloat(params2.Load((240u + ((v14473.y >> 2u) & 12u))));
            float v14561 = mad((-v14536), v14536, 1.0f);
            precise float v14563 = exp2((-1.442695f * v14537)) + v14515.y;
            float v14564 = saturate(v14563);
            precise float v14565 = 1.5f * log2(v14549);
            float v14568 = mad((v14515.z - v14564), v14464, v14564);
            precise float v14570 = v14561 * rcp(exp2(v14565));
            float v14573 = 0.07957747f * select((v14561 == 0.0f), 0.0f, v14570);
            float v14578 = asfloat(v13465);
            float v14579 = v14568 * v14578;
            float v14585 = exposure * (0.88622755f * (v14489.z - v14493.z));
            float v14587 = exposure * (0.88622755f * (v14489.y - v14493.y));
            float v14588 = exposure * (0.88622755f * (v14489.x - v14493.x));
            float v14594 = mad(v14587, v14529, (exposure * (0.88622755f * v14493.y)));
            float v14595 = mad(v14588, v14529, (exposure * (0.88622755f * v14493.x)));
            float v14596 = mad(v14585, v14529, (exposure * (0.88622755f * v14493.z)));
            float v14597 = v14524.z * v14579;
            uint v14598 = asuint(v14597);
            float v14600 = saturate((1.3333334f * (-0.25f + v14568)));
            float v14602 = v14522.z * v14578;
            float v14603 = asfloat(v14396);
            float v14607 = v14596 * v14603;
            uint v14608 = asuint(v14607);
            float v14610 = v13394 * v14600;
            float v14611 = v13392 * v14600;
            float v14612 = v13389 * v14600;
            float v14613 = v14558 * ((v14524.x * v14579) * v14502.x);
            uint v14614 = asuint(v14613);
            float v14615 = (v14595 * v14603) * v14602;
            uint v14616 = asuint(v14615);
            float v14617 = (v14594 * v14603) * v14602;
            float v14619 = v14607 * v14602;
            float v14624 = max(min(v14612, 0.0f), min(max(v14612, 0.0f), v14553));
            float v14628 = max(min(v14611, 0.0f), min(max(v14611, 0.0f), v14553));
            uint v14629 = asuint(v14628);
            float v14630 = mad((v14558 * ((v14524.y * v14579) * v14502.y)), v14573, v14617);
            float v14632 = mad((v14558 * (v14597 * v14502.z)), v14573, v14619);
            float v14637 = max(min(v14610, 0.0f), min(max(v14610, 0.0f), v14553));
            uint v14638 = asuint(v14637);
            float v14639 = mad(v14613, v14573, v14615);
            float v14641 = v14628 * v14578;
            uint v14642 = asuint(v14641);
            uint v14644 = select(and((v14518.w == 0u), v14500), v14396, 0x3f800000u);
            float v14645 = mad(v14630, v14507, ((v14520.w * asfloat(v14366)) * v14617));
            float v14646 = v14637 * v14578;
            uint v14647 = asuint(v14646);
            float v14649 = v14624 * v14578;
            float v14650 = mad(v14632, v14508, ((v14520.w * asfloat(v14365)) * v14619));
            float v14651 = asfloat(v14644);
            uint v14653 = asuint(mad(v14641, v14651, v14645));
            float v14654 = mad(v14646, v14651, mad(v14639, v14506, (v14542 * v14615)));
            uint v14655 = asuint(v14654);
            uint v14657 = asuint(mad(v14649, v14651, v14650));
            v14667 = v14644;
            v14668 = v14649;
            v14669 = v14639;
            v14670 = v14632;
            v14671 = v14630;
            v14672 = v14647;
            v14673 = v14642;
            v14674 = v14543;
            v14675 = v14614;
            v14676 = v14629;
            v14677 = v14638;
            v14678 = v14616;
            v14679 = v14608;
            v14680 = v14657;
            v14681 = v14653;
            v14682 = v14655;
            v14683 = v14598;
        }
        float v14684 = -1.442695f * v13283;
        float v14693 = exp2((v14684 * v14364));
        float v14694 = select(v13279, v14693, v14668);
        float v14695 = exp2((v14684 * v14363));
        float v14696 = select(v13279, v14695, v14669);
        float v14697 = exp2((v14684 * v14362));
        float v14698 = select(v13279, v14697, asfloat(v14667));
        precise float v14699 = 1.0f - v14693;
        precise float v14700 = 1.0f - v14695;
        float v14703 = v14699 * asfloat(v14682);
        float v14704 = select(v13279, v14703, v14363);
        precise float v14705 = 1.0f - v14697;
        float v14708 = v14700 * asfloat(v14681);
        uint v14710 = asuint(select(v13279, v14708, v14364));
        float v14711 = v14703 * rcp(max(1e-06f, v14364));
        float v14712 = select(v13279, v14711, v14670);
        float v14714 = v14705 * asfloat(v14680);
        uint v14716 = asuint(select(v13279, v14714, v14671));
        float v14717 = v14708 * rcp(max(1e-06f, v14363));
        uint v14719 = asuint(select(v13279, v14717, v13283));
        float v14721 = select(v13279, mad(v14711, v13233, v13258), v13258);
        uint v14722 = asuint(v14721);
        precise float v14723 = v14693 * v13233;
        float v14727 = select(or((v14693 == 0.0f), (v13233 == 0.0f)), 0.0f, v14723);
        uint v14729 = asuint(select(v13279, v14727, v13233));
        float v14730 = v14714 * rcp(max(1e-06f, v14362));
        float v14731 = select(v13279, v14730, v14362);
        float v14733 = select(v13279, mad(v14717, v13235, v13260), v13260);
        uint v14734 = asuint(v14733);
        precise float v14735 = v14695 * v13235;
        float v14739 = select(or((v14695 == 0.0f), (v13235 == 0.0f)), 0.0f, v14735);
        float v14740 = select(v13279, v14739, v13235);
        float v14742 = select(v13279, mad(v14730, v13237, v13256), v13256);
        uint v14743 = asuint(v14742);
        precise float v14744 = v14697 * v13237;
        float v14748 = select(or((v14697 == 0.0f), (v13237 == 0.0f)), 0.0f, v14744);
        float v14749 = select(v13279, v14748, v13237);
        v14764 = v14698;
        v14765 = v14694;
        v14766 = v14696;
        v14767 = v14712;
        v14768 = v14719;
        v14769 = v14743;
        v14770 = v14731;
        v14771 = v14749;
        v14772 = v14740;
        v14773 = v14729;
        v14774 = v14704;
        v14775 = v14734;
        v14776 = v14722;
        v14777 = v14710;
        v14778 = v14716;
        v14779 = v14672;
        v14780 = v14673;
        v14781 = v14674;
        v14782 = v14368;
        v14783 = v14369;
        v14784 = v14370;
        v14785 = v14675;
        v14786 = v13465;
        v14787 = v14676;
        v14788 = v14677;
        v14789 = v14396;
        v14790 = v14678;
        v14791 = v14679;
        v14792 = v14680;
        v14793 = v14681;
        v14794 = v14682;
        v14795 = v14683;
    }
    precise float v14796 = -1.0f + v14772;
    uint v14798 = asuint(select(v12903, v14796, v14765));
    precise float v14801 = -1.0f + v14771;
    float v14804 = select(v12903, (asfloat(v14775) * v11385), v14772);
    uint v14805 = asuint(v14804);
    float v14808 = select(v12903, (asfloat(v14769) * v11385), v14770);
    uint v14809 = asuint(v14808);
    float v14811 = select(v12903, mad(v14796, v11385, 1.0f), v14767);
    uint v14812 = asuint(v14811);
    float v14814 = select(v12903, mad((-1.0f + asfloat(v14773)), v11385, 1.0f), v14771);
    uint v14815 = asuint(v14814);
    float v14817 = select(v12903, mad(v14801, v11385, 1.0f), v14764);
    uint v14818 = asuint(v14817);
    float v14821 = select(v12903, (asfloat(v14776) * v11385), v14766);
    uint v14822 = asuint(v14821);
    result.v14835 = v14818;
    result.v14836 = v14798;
    result.v14837 = v14822;
    result.v14838 = v14812;
    result.v14839 = v14768;
    result.v14840 = v14769;
    result.v14841 = v14809;
    result.v14842 = v14815;
    result.v14843 = v14805;
    result.v14844 = v14773;
    result.v14845 = v14774;
    result.v14846 = v14775;
    result.v14847 = v14776;
    result.v14848 = v14777;
    result.v14849 = v14778;
    result.v14850 = v14779;
    result.v14851 = v14780;
    result.v14852 = v14781;
    result.v14853 = v14782;
    result.v14854 = v14783;
    result.v14855 = v14784;
    result.v14856 = v14785;
    result.v14857 = v14786;
    result.v14858 = v14787;
    result.v14859 = v14788;
    result.v14860 = v14789;
    result.v14861 = v14790;
    result.v14862 = v14791;
    result.v14863 = v14792;
    result.v14864 = v14793;
    result.v14865 = v14794;
    result.v14866 = v14795;
    return result;
}

struct ScanFirstLightListResult
{
    uint v17094, v17095, v17096, v17097, v17098, v17099, v17100;
    uint v17101, v17102, v17103, v17104, v17105, v17106, v17107;
    uint v17108, v17109, v17110, v17111;
};

ScanFirstLightListResult scanFirstLightList(
    uint wave, uint4 dispatchWords, uint v15201, uint v15202, uint v15203, uint v15204, uint v15205,
    uint v15206, uint v15207, uint v15208, bool v15271, uint v15475, uint v15476, uint v15477,
    uint v15478, uint v15479, float v15598, float v15612, float v15614, float v15673, uint v15730,
    uint v15759, uint v15760, uint v15761, uint v15762, uint v15763, uint v15764, bool v15765)
{
    ScanFirstLightListResult result;
    // Walk the eight words of the per-probe mask.
    bool scanLights15779 = and(v15765, v15271);
    uint v15780 = select(scanLights15779, 0u, v15762);
    float v15783 = select(scanLights15779, (5e-06f * v15673), asfloat(v15761));
    float v15785 = select(scanLights15779, (0.025f * v15673), v15673);
    uint v15786 = select(scanLights15779, 0u, v15763);
    uint v15787 = select(scanLights15779, 0u, v15764);
    uint v15789 = 0u;
    uint v15790 = v15780;
    uint v15791 = v15786;
    uint v15792 = v15787;
    uint v15793 = v15475;
    uint v15794 = v15476;
    uint v15795 = v15477;
    uint v15796 = v15478;
    uint v15797 = v15479;
    uint v15798 = v15201;
    uint v15799 = v15202;
    uint v15800 = v15203;
    uint v15801 = v15204;
    uint v15802 = v15205;
    uint v15803 = v15206;
    uint v15804 = v15207;
    uint v15805 = v15208;

    uint v15828, v17071, v17072, v17073, v17074, v17075;
    uint v17076, v17077, v17078, v17079, v17080, v17081;
    uint v17082, v17083, v17084, v17085;
    [loop] while (true)
    {
        uint v15829;
        if (v15789 == 0u)
        {
            uint v15826 = select(scanLights15779, v15759, v15793);
            v15828 = v15826;
            v15829 = v15794;
        }
        else
        {
            uint v15811 = (1u << ((v15789 + 0xffffffffu) & 31u)) & v15760;

            uint v15823;
            if (and((0u != v15811), scanLights15779))
            {
                float4 v15819 = values10[min((v15789 + v15730), 0x07ffffffu)];
                uint v15821 = asuint(v15819.x);
                v15823 = v15821;
            }
            else
            {
                uint v15815 = select(scanLights15779, 0u, v15793);
                v15823 = v15815;
            }
            uint v15824 = select(scanLights15779, v15811, v15794);
            v15828 = v15823;
            v15829 = v15824;
        }
        uint union16088 = combinedMask(wave, 72u, v15789, select(scanLights15779, v15828, 0u));
        if (union16088 == 0u)
        {
            v17071 = v15790;
            v17072 = v15791;
            v17073 = v15792;
            v17074 = v15829;
            v17075 = v15795;
            v17076 = v15796;
            v17077 = v15797;
            v17078 = v15798;
            v17079 = v15799;
            v17080 = v15800;
            v17081 = v15801;
            v17082 = v15802;
            v17083 = v15803;
            v17084 = v15804;
            v17085 = v15805;
        }
        else
        {
            uint v16091 = select(scanLights15779, union16088, v15829);
            uint v16093 = (v15789 << 5u) + 0xfffffff8u;
            uint v16095 = 0u;
            uint v16096 = v15790;
            uint v16097 = v15791;
            uint v16098 = v15792;
            uint v16099 = v16091;
            uint v16100 = v15795;
            uint v16101 = v15796;
            uint v16102 = v15797;
            uint v16103 = v15798;
            uint v16104 = v15799;
            uint v16105 = v15800;
            uint v16106 = v15801;
            uint v16107 = v15802;
            uint v16108 = v15803;
            uint v16109 = v15804;
            uint v16110 = v15805;
            uint remaining16094 = union16088;

            uint v17046, v17047, v17048, v17049, v17050, v17051;
            uint v17052, v17053, v17054, v17055, v17056, v17057;
            uint v17058, v17059, v17060;
            [loop] while (true)
            {
                uint v16139 = uint(firstbitlow(remaining16094));
                uint v16141 = 1u << (v16139 & 31u);
                uint v16142 = v16141 & v15828;
                if (and((0u != v16142), scanLights15779))
                {
                    uint v16149 = (v16093 + v16139) << 9u;
                    uint v16151 = (dispatchWords.y >> 28u) & 12u;
                    uint v16152 = v16149 + v16151;
                    float3 v16154 = asfloat(data0.Load3(min(v16152, 0x7fffffc0u)));
                    uint v16159 = (v16149 + 16u) + v16151;
                    uint3 v16161 = data0.Load3(min(v16159, 0x7fffffc0u));
                    uint v16165 = 0x7fffffc0u - v16151;
                    uint4 v16168 = data0.Load4((min((v16149 | 32u), v16165) + v16151));
                    float v16174 = f16tof32((v16161.y >> 16u));
                    float v16176 = v16154.y - v15598;
                    float v16177 = v16154.x - v15612;
                    float v16179 = f16tof32((v16168.x >> 16u));
                    float v16181 = f16tof32(v16161.y);
                    float v16184 = f16tof32(v16168.x);
                    float v16188 = f16tof32(v16161.z);
                    float v16189 = mad(v16188, v16188, mad(v16181, v16181, (v16174 * v16174)));
                    float v16190 = v16154.z - v15614;
                    float v16192 = f16tof32(v16168.y);
                    float v16193 = mad(v16192, v16192, mad(v16184, v16184, (v16179 * v16179)));
                    float v16195 = rsqrt(max(v16189, 1.1754944e-38f));
                    float v16196 = mad(v16190, v16190, mad(v16177, v16177, (v16176 * v16176)));
                    float v16198 = rsqrt(max(v16193, 1.1754944e-38f));
                    float v16200 = rsqrt(max(v16196, 1.1754944e-38f));
                    float v16201 = v16195 * v16181;
                    float v16202 = v16195 * v16174;
                    float v16203 = v16195 * v16188;
                    float v16204 = v16198 * v16192;
                    float v16205 = v16198 * v16184;
                    float v16206 = v16198 * v16179;
                    float v16210 = v16200 * v16177;
                    float v16211 = v16200 * v16176;
                    float v16212 = v16200 * v16190;
                    float v16214 = mad(v16205, v16203, (-(v16204 * v16201)));
                    float v16216 = mad(v16204, v16202, (-(v16206 * v16203)));
                    float v16218 = mad(v16206, v16201, (-(v16205 * v16202)));
                    uint v16223 = v16159 >= 0x7fffffc0u ? v16161.x : v16161.z;

                    uint v16405;
                    if ((v16161.z & 0x00020000u) != 0u)
                    {
                        v16405 = 0u;
                    }
                    else
                    {
                        float v16227 = select((((v16223 >> 20u) & 1u) == 1u), 0.0f, 1.0f);

                        float v16388;
                        if ((v16223 & 0x01000000u) == 0u)
                        {
                            v16388 = v16227;
                        }
                        else
                        {
                            uint v16234 = data0.Load(min(((v16149 + 60u) + v16151), 0x7fffffc0u));

                            float v16377 = lightPlaneMask(v16149, v16151, v16234 >> 24u, -float3(v16177, v16176, v16190));
                            float v16384 = select((((v16223 >> 27u) & 1u) == 1u), (1.0f - v16377), v16377);
                            float v16385 = v16227 * v16384;
                            v16388 = v16385;
                        }
                        float v16392 = rcp(max(0.0001f, v15783)) * f16tof32(v16168.w);
                        uint v16397 = v16161.x >> 17u;
                        float v16401 = (f16tof32((32736u & v16397)) * v16388) * saturate(v16392);
                        uint v16402 = asuint(v16401);
                        v16405 = v16402;
                    }
                    uint v16406 = asuint(v16176);
                    uint v16407 = asuint(v16177);
                    uint v16409 = asuint(v16190);
                    uint v16410 = asuint(v16201);
                    uint v16411 = asuint(v16202);
                    uint v16412 = asuint(v16203);
                    float v16413 = f16tof32((v16168.w >> 16u));
                    uint v16414 = asuint(v16413);
                    uint v16415 = asuint(v16214);
                    uint v16416 = asuint(v16216);
                    uint v16417 = asuint(v16218);
                    float v16423 = asfloat(v16405);

                    float v17013;
                    uint v17014, v17015, v17016, v17017, v17018, v17019;
                    uint v17020, v17021, v17022, v17023, v17024;
                    float v17025, v17026, v17027, v17028;
                    if (or((0.0f < v16423), (0.0f > v16423)))
                    {
                        uint v16429 = v16223 >> 30u;
                        float v16432 = f16tof32(v16168.w);
                        float v16433 = v16432 * v16432;
                        float v16435 = mad(v16190, v16203, mad(v16177, v16201, (v16176 * v16202)));
                        float2 v16438 = asfloat(data0.Load2(min(((v16149 + 56u) + v16151), 0x7fffffc0u)));
                        float2 v16446 = asfloat(data0.Load2(min(((v16149 + 88u) + v16151), 0x7fffffc0u)));
                        float v16448 = v16446.y;
                        float v16449 = f16tof32(asuint(v16438.y));

                        float v16983;
                        uint v16984, v16985, v16986, v16987, v16988, v16989;
                        uint v16990, v16991, v16992, v16993, v16994;
                        float v16995;
                        if (v16429 != 1u)
                        {
                            if (v16429 != 0u)
                            {
                                if (v16429 != 2u)
                                {
                                    float v16969;
                                    uint v16970, v16971, v16972, v16973, v16974, v16975;
                                    uint v16976, v16977, v16978, v16979, v16980;
                                    float v16981;
                                    if (-0.0f > v16435)
                                    {
                                        float v16652 = f16tof32(v16168.w);
                                        uint v16653 = asuint(v16652);
                                        float v16661 = -v16177;
                                        float v16668 = mad((-v16214), v16413, mad(v16652, (-v16206), v16176));
                                        float v16669 = mad(v16216, v16413, mad(v16205, v16652, v16177));
                                        float v16670 = -v16190;
                                        float v16671 = mad(v16670, v16204, mad(v16661, v16205, (-(v16176 * v16206))));
                                        float v16672 = mad(v16670, v16218, mad(v16661, v16216, (-(v16176 * v16214))));
                                        float v16673 = mad(v16214, v16413, mad(v16206, v16652, v16176));
                                        float v16675 = mad((-v16218), v16413, mad(v16652, (-v16204), v16190));
                                        bool v16676 = 0.0f <= v16671;
                                        float v16677 = -v16672;
                                        float v16678 = -v16176;
                                        bool v16682 = 0.0f <= v16672;
                                        uint v16684 = select(v16676, v16653, (v16653 ^ 0x80000000u));
                                        float v16690 = -asfloat(v16684);
                                        float v16691 = mad(v16690, v16206, mad(v16677, v16214, v16678));
                                        float v16692 = mad(v16690, v16205, mad(v16677, v16216, v16661));
                                        float v16693 = mad(v16690, v16204, mad(v16677, v16218, v16670));
                                        float v16695 = mad(v16204, v16652, (-(v16218 * v16413)));
                                        float v16696 = (v16446.x * v16423) * saturate(mad(v16196, v16449, v16438.x));
                                        uint4 v16699 = data0.Load4(min(v16152, 0x7fffffc0u));
                                        uint4 v16702 = data0.Load4(min(v16159, 0x7fffffc0u));
                                        float v16705 = mad(v16693, v16693, mad(v16692, v16692, (v16691 * v16691)));
                                        float v16707 = rsqrt(max(v16705, 1.1754944e-38f));
                                        float v16709 = f16tof32(v16699.w) * v16196;
                                        float v16719 = mad(v16206, v16652, (-(v16214 * v16413)));
                                        float v16720 = -v16671;
                                        float v16722 = mad((v16707 * v16692), v16205, ((v16707 * v16691) * v16206));
                                        uint v16725 = asuint(mad((v16707 * v16693), v16204, v16722));
                                        float v16729 = mad(v16205, v16652, (-(v16216 * v16413)));
                                        uint v16734 = select(v16682, v16414, (v16414 ^ 0x80000000u));
                                        float v16736 = mad((-v16216), v16413, mad(v16652, (-v16205), v16177));
                                        float v16737 = mad(v16218, v16413, mad(v16204, v16652, v16190));
                                        uint v16739 = select(v16676, (v16725 ^ 0x80000000u), v16725);
                                        float v16741 = -asfloat(v16734);
                                        float v16742 = mad(v16741, v16214, mad(v16720, v16206, v16678));
                                        float v16743 = mad(v16741, v16216, mad(v16720, v16205, v16661));
                                        float v16744 = mad(v16741, v16218, mad(v16720, v16204, v16670));
                                        float v16749 = mad(asfloat(v16739), f16tof32(v16702.w), f16tof32((v16702.w >> 16u)));
                                        float v16750 = saturate(v16749);
                                        uint v16751 = asuint(v16750);
                                        float v16753 = saturate(mad((-v16709), v16709, 1.0f)) * v16750;
                                        float v16755 = mad(v16744, v16744, mad(v16743, v16743, (v16742 * v16742)));
                                        float v16757 = rsqrt(max(v16755, 1.1754944e-38f));
                                        float v16764 = v16695 + v16190;
                                        float v16766 = v16190 - v16695;
                                        float v16768 = mad((v16757 * v16743), v16216, ((v16757 * v16742) * v16214));
                                        float v16769 = mad(v16675, v16675, mad(v16736, v16736, (v16668 * v16668)));
                                        float v16770 = mad(v16737, v16737, mad(v16669, v16669, (v16673 * v16673)));
                                        uint v16772 = asuint(mad((v16757 * v16744), v16218, v16768));
                                        float v16773 = v16719 + v16176;
                                        float v16775 = rsqrt(max(v16769, 1.1754944e-38f));
                                        float v16776 = v16729 + v16177;
                                        float v16777 = v16176 - v16719;
                                        float v16778 = v16177 - v16729;
                                        float v16781 = rsqrt(max(v16770, 1.1754944e-38f));
                                        uint v16783 = select(v16682, (v16772 ^ 0x80000000u), v16772);
                                        float v16785 = v16775 * v16736;
                                        float v16787 = v16775 * v16668;
                                        float v16788 = v16775 * v16675;
                                        float v16789 = mad(v16764, v16764, mad(v16776, v16776, (v16773 * v16773)));
                                        float v16794 = mad(asfloat(v16783), f16tof32(v16168.z), f16tof32((v16168.z >> 16u)));
                                        float v16795 = saturate(v16794);
                                        float v16798 = rsqrt(max(v16789, 1.1754944e-38f));
                                        float v16799 = v16753 * v16795;
                                        float v16800 = mad(v16766, v16766, mad(v16778, v16778, (v16777 * v16777)));
                                        float v16803 = rsqrt(max(v16800, 1.1754944e-38f));
                                        float v16804 = v16798 * v16776;
                                        float v16805 = v16798 * v16773;
                                        float v16806 = v16798 * v16764;
                                        float v16807 = v16781 * v16737;
                                        float v16808 = v16781 * v16669;
                                        float v16809 = v16781 * v16673;
                                        float v16813 = v16803 * v16778;
                                        float v16814 = v16803 * v16777;
                                        float v16815 = v16803 * v16766;
                                        float v16817 = mad(v16806, v16787, (-(v16805 * v16788)));
                                        float v16820 = mad(v16808, v16806, (-(v16807 * v16804)));
                                        float v16823 = mad(v16805, v16785, (-(v16804 * v16787)));
                                        float v16825 = mad(v16804, v16788, (-(v16806 * v16785)));
                                        float v16827 = mad(v16807, v16805, (-(v16809 * v16806)));
                                        float v16830 = mad(v16809, v16804, (-(v16808 * v16805)));
                                        float v16833 = mad(v16813, v16807, (-(v16815 * v16808)));
                                        float v16836 = mad(v16815, v16809, (-(v16814 * v16807)));
                                        float v16839 = mad(v16814, v16808, (-(v16813 * v16809)));
                                        float v16842 = mad(v16814, v16788, (-(v16815 * v16787)));
                                        float v16846 = mad(v16815, v16785, (-(v16813 * v16788)));
                                        float v16849 = mad(v16813, v16787, (-(v16814 * v16785)));
                                        float v16855 = mad(v16823, v16823, mad(v16817, v16817, (v16825 * v16825)));
                                        float v16856 = mad(v16830, v16830, mad(v16827, v16827, (v16820 * v16820)));
                                        float v16857 = mad(v16839, v16839, mad(v16836, v16836, (v16833 * v16833)));
                                        float v16859 = rsqrt(max(v16855, 1.1754944e-38f));
                                        float v16861 = rsqrt(max(v16856, 1.1754944e-38f));
                                        float v16862 = v16859 * v16817;
                                        float v16863 = v16859 * v16825;
                                        float v16866 = rsqrt(max(v16857, 1.1754944e-38f));
                                        float v16867 = v16859 * v16823;
                                        float v16868 = v16861 * v16820;
                                        float v16869 = v16861 * v16827;
                                        float v16871 = v16861 * v16830;
                                        float v16873 = mad(v16849, v16849, mad(v16842, v16842, (v16846 * v16846)));
                                        float v16874 = v16866 * v16833;
                                        float v16875 = v16866 * v16836;
                                        float v16877 = v16866 * v16839;
                                        float v16879 = rsqrt(max(v16873, 1.1754944e-38f));
                                        float v16881 = mad(v16867, v16871, mad(v16862, v16869, (v16863 * v16868)));
                                        float v16884 = abs(v16881);
                                        float v16887 = v16879 * v16846;
                                        float v16888 = v16879 * v16842;
                                        float v16889 = mad(v16871, v16877, mad(v16869, v16875, (v16868 * v16874)));
                                        float v16890 = mad(mad(-0.0043601324f, v16884, 0.019467467f), v16884, -0.045130268f);
                                        float v16891 = v16879 * v16849;
                                        float v16898 = abs(v16889);
                                        float v16901 = mad(mad(v16890, v16884, 0.08797309f), v16884, -0.21453293f);
                                        float v16902 = sqrt((1.0f - v16884));
                                        float v16903 = mad(v16877, v16891, mad(v16875, v16888, (v16874 * v16887)));
                                        float v16904 = mad(mad(-0.0043601324f, v16898, 0.019467467f), v16898, -0.045130268f);
                                        float v16905 = mad(v16891, v16867, mad(v16888, v16862, (v16887 * v16863)));
                                        float v16906 = mad(v16901, v16884, 1.5707964f);
                                        float v16908 = abs(v16903);
                                        float v16911 = abs(v16905);
                                        float v16913 = mad(v16795, -2.0f, 3.0f);
                                        uint v16914 = asuint(v16913);
                                        float v16916 = mad(mad(-0.0043601324f, v16908, 0.019467467f), v16908, -0.045130268f);
                                        float v16920 = mad(mad(v16904, v16898, 0.08797309f), v16898, -0.21453293f);
                                        float v16923 = mad(mad(-0.0043601324f, v16911, 0.019467467f), v16911, -0.045130268f);
                                        float v16924 = sqrt((1.0f - v16898));
                                        float v16925 = mad(v16920, v16898, 1.5707964f);
                                        float v16926 = mad(mad(v16916, v16908, 0.08797309f), v16908, -0.21453293f);
                                        float v16928 = sqrt((1.0f - v16908));
                                        uint v16929 = asuint(v16928);
                                        bool v16930 = -0.0f > v16889;
                                        float v16931 = select((-0.0f > v16881), (v16906 * v16902), mad((-v16906), v16902, 3.1415927f));
                                        float v16933 = mad(v16926, v16908, 1.5707964f);
                                        float v16934 = (v16696 * mad(-2.0f, v16750, 3.0f)) * v16913;
                                        uint v16935 = asuint(v16934);
                                        float v16936 = v16925 * v16924;
                                        float v16939 = mad((-v16925), v16924, 3.1415927f);
                                        float v16941 = mad(mad(v16923, v16911, 0.08797309f), v16911, -0.21453293f);
                                        float v16942 = sqrt((1.0f - v16911));
                                        float v16943 = v16934 * (v16799 * v16799);
                                        uint v16945 = select(v16930, asuint(v16936), asuint(v16939));
                                        float v16949 = mad(v16941, v16911, 1.5707964f);
                                        uint v16950 = asuint(v16949);
                                        float v16952 = (-6.2831855f + v16931) + select(v16930, v16936, v16939);
                                        uint v16953 = asuint(v16952);
                                        float v16954 = v16949 * v16942;
                                        uint v16955 = asuint(v16954);
                                        float v16957 = mad((-v16949), v16942, 3.1415927f);
                                        uint v16958 = asuint(v16957);
                                        bool v16959 = -0.0f > v16905;
                                        float v16960 = select((-0.0f > v16903), (v16933 * v16928), mad((-v16933), v16928, 3.1415927f));
                                        uint v16962 = select(v16959, v16955, v16958);
                                        float v16964 = (v16952 + v16960) + select(v16959, v16954, v16957);
                                        float v16965 = max(0.0f, v16964);
                                        uint v16966 = asuint(v16965);
                                        float v16967 = v16943 * v16965;
                                        v16969 = v16943;
                                        v16970 = v16935;
                                        v16971 = v16966;
                                        v16972 = v16962;
                                        v16973 = v16953;
                                        v16974 = v16958;
                                        v16975 = v16955;
                                        v16976 = v16945;
                                        v16977 = v16950;
                                        v16978 = v16929;
                                        v16979 = v16914;
                                        v16980 = v16751;
                                        v16981 = v16967;
                                    }
                                    else
                                    {
                                        v16969 = v16196;
                                        v16970 = v16405;
                                        v16971 = v16406;
                                        v16972 = v16409;
                                        v16973 = v16407;
                                        v16974 = v16414;
                                        v16975 = v16417;
                                        v16976 = v16412;
                                        v16977 = v16415;
                                        v16978 = v16416;
                                        v16979 = v16410;
                                        v16980 = v16411;
                                        v16981 = 0.0f;
                                    }
                                    v16983 = v16969;
                                    v16984 = v16970;
                                    v16985 = v16971;
                                    v16986 = v16972;
                                    v16987 = v16973;
                                    v16988 = v16974;
                                    v16989 = v16975;
                                    v16990 = v16976;
                                    v16991 = v16977;
                                    v16992 = v16978;
                                    v16993 = v16979;
                                    v16994 = v16980;
                                    v16995 = v16981;
                                }
                                else
                                {
                                    float v16584 = v16413 * v16202;
                                    float v16585 = v16413 * v16201;
                                    float v16586 = v16413 * v16203;
                                    uint v16587 = asuint(v16586);
                                    float v16590 = mad(v16586, v16586, mad(v16585, v16585, (v16584 * v16584)));
                                    float4 v16592 = asfloat(data0.Load4(min(v16152, 0x7fffffc0u)));
                                    float v16599 = mad(-0.5f, v16413, -0.0f);
                                    float v16600 = mad(v16202, v16599, v16592.y);
                                    uint v16601 = asuint(v16600);
                                    float v16602 = mad(v16201, v16599, v16592.x);
                                    float v16603 = mad(v16203, v16599, v16592.z);
                                    uint v16604 = asuint(v16603);
                                    float v16606 = v15612 - v16602;
                                    uint v16607 = asuint(v16606);
                                    float v16608 = v15614 - v16603;
                                    uint v16609 = asuint(v16608);
                                    float v16612 = mad(v16606, v16585, ((v15598 - v16600) * v16584));
                                    float v16613 = mad(v16608, v16586, v16612);
                                    uint v16614 = asuint(v16613);
                                    precise float v16615 = v16613 * rcp(v16590);
                                    float v16618 = saturate(select((v16613 == 0.0f), 0.0f, v16615));
                                    float v16619 = mad(v16618, v16585, (v16602 - v15612));
                                    uint v16620 = asuint(v16619);
                                    float v16622 = mad(v16618, v16584, (v16600 - v15598));
                                    float v16626 = mad(v16618, v16586, (v16603 - v15614));
                                    uint v16627 = asuint(v16626);
                                    float v16628 = mad(v16626, v16626, mad(v16619, v16619, (v16622 * v16622)));
                                    float v16630 = v16628 * f16tof32(asuint(v16592.w));
                                    float v16633 = saturate(mad((-v16630), v16630, 1.0f));
                                    float v16637 = saturate(mad(v16449, v16628, v16438.x));
                                    uint v16638 = asuint(v16637);
                                    float v16640 = ((v16633 * v16633) * v16423) * v16637;
                                    uint v16641 = asuint(v16640);
                                    precise float v16643 = v16433 * rcp((v16628 + v15785));
                                    float v16646 = v16446.x * select((v16433 == 0.0f), 0.0f, v16643);
                                    float v16647 = v16646 * v16640;
                                    v16983 = v16646;
                                    v16984 = v16641;
                                    v16985 = v16638;
                                    v16986 = v16627;
                                    v16987 = v16587;
                                    v16988 = v16604;
                                    v16989 = v16620;
                                    v16990 = v16609;
                                    v16991 = v16607;
                                    v16992 = v16601;
                                    v16993 = v16614;
                                    v16994 = v16411;
                                    v16995 = v16647;
                                }
                            }
                            else
                            {
                                precise float v16559 = rcp((v16196 + v15785)) * v16433;
                                uint v16564 = data0.Load(min(((v16149 + 12u) + v16151), 0x7fffffc0u));
                                float v16566 = v16446.x * select((v16433 == 0.0f), 0.0f, v16559);
                                uint v16567 = asuint(v16566);
                                float v16569 = f16tof32(v16564) * v16196;
                                float v16574 = saturate(mad((-v16569), v16569, 1.0f));
                                float v16575 = v16574 * v16574;
                                uint v16576 = asuint(v16575);
                                float v16577 = v16575 * v16423;
                                uint v16578 = asuint(v16577);
                                float v16579 = v16577 * saturate(mad(v16196, v16449, v16438.x));
                                float v16580 = v16566 * v16579;
                                v16983 = v16579;
                                v16984 = v16578;
                                v16985 = v16567;
                                v16986 = v16576;
                                v16987 = v16407;
                                v16988 = v16414;
                                v16989 = v16417;
                                v16990 = v16412;
                                v16991 = v16415;
                                v16992 = v16416;
                                v16993 = v16410;
                                v16994 = v16411;
                                v16995 = v16580;
                            }
                        }
                        else
                        {
                            uint v16451 = asuint(v16448);
                            float v16455 = mad(v16202, v16435, (-v16176));
                            float v16457 = mad(v16201, v16435, (-v16177));
                            float v16460 = mad(v16203, v16435, (-v16190));
                            float v16469 = max(0.0f, ((-v16435) - f16tof32((v16451 >> 16u))));
                            float v16476 = saturate((v16469 * f16tof32(v16451)));
                            float v16477 = mad(v16460, v16460, mad(v16457, v16457, (v16455 * v16455)));
                            float v16478 = mad((-v16203), v16212, mad(v16201, (-v16210), (-(v16202 * v16211))));
                            uint4 v16481 = data0.Load4(min(v16152, 0x7fffffc0u));
                            uint4 v16484 = data0.Load4(min(v16159, 0x7fffffc0u));
                            uint2 v16488 = data0.Load2(min(((v16149 + 64u) + v16151), 0x7fffffc0u));
                            float v16493 = sqrt(v16477);
                            uint v16494 = asuint(v16493);
                            float v16496 = f16tof32(v16481.w) * v16196;
                            float v16501 = f16tof32((v16488.y >> 16u));
                            float v16506 = mad(saturate(v16478), f16tof32(v16484.w), f16tof32((v16484.w >> 16u)));
                            float v16507 = saturate(v16506);
                            uint v16508 = asuint(v16507);
                            float v16511 = saturate(mad((-v16496), v16496, 1.0f));
                            float v16512 = 0.003921569f * float((v16488.x >> 24u));
                            float v16513 = (v16476 * v16476) * (f16tof32(v16488.y) - v16501);
                            uint v16514 = asuint(v16513);
                            float v16515 = -v16507;
                            float v16517 = v16507 * v16507;
                            float v16519 = mad(v16512, v16202, v16176);
                            float v16520 = mad(v16512, v16201, v16177);
                            float v16521 = mad(v16512, v16203, v16190);
                            float v16522 = mad(v16513, mad(v16476, -2.0f, 3.0f), v16501);
                            uint v16523 = asuint(v16522);
                            float v16527 = mad(v16515, v16507, mad(v16515, v16507, 3.0f));
                            float v16528 = ((v16511 * v16511) * v16423) * saturate(mad(v16196, v16449, v16438.x));
                            float v16531 = saturate((v16522 * v16493));
                            float v16533 = mad(v16521, v16521, mad(v16520, v16520, (v16519 * v16519)));
                            float v16536 = mad((v16517 * v16517), v16527, mad(v16507, v16515, v16507));
                            uint v16537 = asuint(v16536);
                            float v16539 = mad(v16531, -2.0f, 3.0f);
                            uint v16540 = asuint(v16539);
                            float v16544 = mad((-(v16531 * v16531)), v16539, 1.0f);
                            uint v16545 = asuint(v16544);
                            float v16546 = ((v16528 * v16507) * v16536) * v16544;
                            precise float v16547 = v16433 * rcp(((v16433 + v15785) + v16533));
                            float v16550 = v16446.x * select((v16433 == 0.0f), 0.0f, v16547);
                            uint v16551 = asuint(v16550);
                            float v16552 = v16550 * v16546;
                            v16983 = v16546;
                            v16984 = v16551;
                            v16985 = v16545;
                            v16986 = v16537;
                            v16987 = v16540;
                            v16988 = v16494;
                            v16989 = v16523;
                            v16990 = v16412;
                            v16991 = v16514;
                            v16992 = v16508;
                            v16993 = v16410;
                            v16994 = v16411;
                            v16995 = v16552;
                        }
                        uint v16999 = v16161.x & 511u;
                        uint v17003 = (v16999 << 4u) + ((dispatchWords.y >> 22u) & 12u);
                        float4 v17004 = asfloat(data3.Load4(v17003));
                        float v17009 = v17004.z * v17004.w;
                        float v17010 = v17004.y * v17004.w;
                        float v17011 = v17004.x * v17004.w;
                        v17013 = v16983;
                        v17014 = v16984;
                        v17015 = v16985;
                        v17016 = v16986;
                        v17017 = v16987;
                        v17018 = v16988;
                        v17019 = v16989;
                        v17020 = v16990;
                        v17021 = v16991;
                        v17022 = v16992;
                        v17023 = v16993;
                        v17024 = v16994;
                        v17025 = v17009;
                        v17026 = v16995;
                        v17027 = v17010;
                        v17028 = v17011;
                    }
                    else
                    {
                        v17013 = v16196;
                        v17014 = v16405;
                        v17015 = v16406;
                        v17016 = v16409;
                        v17017 = v16407;
                        v17018 = v16414;
                        v17019 = v16417;
                        v17020 = v16412;
                        v17021 = v16415;
                        v17022 = v16416;
                        v17023 = v16410;
                        v17024 = v16411;
                        v17025 = 0.0f;
                        v17026 = 0.0f;
                        v17027 = 0.0f;
                        v17028 = 0.0f;
                    }
                    bool v17029 = 0.0f < v17026;
                    float v17030 = 0.07957747f * v17026;
                    uint v17032 = asuint(select(v17029, v17030, v17013));
                    float v17033 = asfloat(v16098);
                    float v17035 = select(v17029, mad(v17030, v17028, v17033), v17033);
                    uint v17036 = asuint(v17035);
                    float v17037 = asfloat(v16097);
                    float v17039 = select(v17029, mad(v17030, v17027, v17037), v17037);
                    uint v17040 = asuint(v17039);
                    float v17041 = asfloat(v16096);
                    float v17043 = select(v17029, mad(v17030, v17025, v17041), v17041);
                    uint v17044 = asuint(v17043);
                    v17046 = v17044;
                    v17047 = v17040;
                    v17048 = v17036;
                    v17049 = v17032;
                    v17050 = v17014;
                    v17051 = v17015;
                    v17052 = v17016;
                    v17053 = v17017;
                    v17054 = v17018;
                    v17055 = v17019;
                    v17056 = v17020;
                    v17057 = v17021;
                    v17058 = v17022;
                    v17059 = v17023;
                    v17060 = v17024;
                }
                else
                {
                    uint v16146 = select(scanLights15779, v16142, v16099);
                    v17046 = v16096;
                    v17047 = v16097;
                    v17048 = v16098;
                    v17049 = v16146;
                    v17050 = v16100;
                    v17051 = v16101;
                    v17052 = v16102;
                    v17053 = v16103;
                    v17054 = v16104;
                    v17055 = v16105;
                    v17056 = v16106;
                    v17057 = v16107;
                    v17058 = v16108;
                    v17059 = v16109;
                    v17060 = v16110;
                }
                uint v17062 = v16095 + 1u;
                bool v17064 = or((remaining16094 == v16141), (v17062 >= 4096u));
                if (v17064) break;
                uint v17066 = v16141 ^ remaining16094;
                uint v17067 = select(scanLights15779, v17066, v17049);
                v16095 = v17062;
                v16096 = v17046;
                v16097 = v17047;
                v16098 = v17048;
                v16099 = v17067;
                v16100 = v17050;
                v16101 = v17051;
                v16102 = v17052;
                v16103 = v17053;
                v16104 = v17054;
                v16105 = v17055;
                v16106 = v17056;
                v16107 = v17057;
                v16108 = v17058;
                v16109 = v17059;
                v16110 = v17060;
                remaining16094 = v17066;
            }
            v17071 = v17046;
            v17072 = v17047;
            v17073 = v17048;
            v17074 = v17049;
            v17075 = v17050;
            v17076 = v17051;
            v17077 = v17052;
            v17078 = v17053;
            v17079 = v17054;
            v17080 = v17055;
            v17081 = v17056;
            v17082 = v17057;
            v17083 = v17058;
            v17084 = v17059;
            v17085 = v17060;
        }
        uint v17086 = v15789 + 1u;
        if (v17086 == 8u) break;
        v15789 = v17086;
        v15790 = v17071;
        v15791 = v17072;
        v15792 = v17073;
        v15793 = v15828;
        v15794 = v17074;
        v15795 = v17075;
        v15796 = v17076;
        v15797 = v17077;
        v15798 = v17078;
        v15799 = v17079;
        v15800 = v17080;
        v15801 = v17081;
        v15802 = v17082;
        v15803 = v17083;
        v15804 = v17084;
        v15805 = v17085;
    }
    uint v17089 = asuint(v15783);
    uint v17090 = asuint(v15785);
    result.v17094 = v17071;
    result.v17095 = v17072;
    result.v17096 = v17073;
    result.v17097 = v17089;
    result.v17098 = v17090;
    result.v17099 = v15828;
    result.v17100 = v17074;
    result.v17101 = v17075;
    result.v17102 = v17076;
    result.v17103 = v17077;
    result.v17104 = v17078;
    result.v17105 = v17079;
    result.v17106 = v17080;
    result.v17107 = v17081;
    result.v17108 = v17082;
    result.v17109 = v17083;
    result.v17110 = v17084;
    result.v17111 = v17085;
    return result;
}

struct ShadeFirstLayerResult
{
    float v17337;
    uint v17338, v17339, v17340;
    float v17341, v17342;
    uint v17343, v17344;
    float v17345;
    uint v17346, v17347, v17348, v17349, v17350, v17351, v17352;
    uint v17353, v17354, v17355;
    float v17356;
    uint v17357, v17358, v17359, v17360, v17361, v17362, v17363;
    uint v17364, v17365, v17366, v17367, v17368, v17369, v17370;
    uint v17371, v17372, v17373, v17374, v17375, v17376, v17377;
};

ShadeFirstLayerResult shadeFirstLayer(
    uint wave, uint4 dispatchWords, uint dataBias, float4 v179, float v288, float v289, float v290,
    float v424, float v426, float exposure, float v530, bool needsUpdate, float hitDistance,
    bool inactive, float v634, float v641, bool v644, bool v645, uint lightingFlags, bool v769,
    bool nearHit, uint recordDescriptor, bool useRecordBias, ByteAddressBuffer lightRecords, bool v784, float v798, float v805,
    float v811, float v815, float v816, float v824, float v836, float v848, uint v904, bool v905,
    bool v926, bool v1969, bool v1980, uint v2107, bool v2245, bool v2246, bool v2247, bool v2398,
    bool v2399, bool v3346, float v4332, uint v6546, uint v6548, uint v6549, uint lightGridSize,
    uint v11134, uint v11135, uint v11136, float v11137, uint v11141, uint v11142, uint v11143,
    uint v11144, uint v11145, uint v11146, uint v11147, uint v11148, uint v11149, uint v11150,
    uint v11151, uint v11152, uint v11153, uint v11154, uint v11155, uint v11156, uint v11157,
    uint v11158, uint v11159, uint v11160, uint v11161, uint v11162, uint v11163, uint v11164,
    uint v11165, uint v11315, float v11316, uint v11317, uint v11318, uint v11319, uint v11320,
    uint v11321, uint v11322, uint v11323, uint v11324, uint v11325, uint v11326, float v11327,
    float v11328, float v11330, float v11331, float v11332, float v11334, float v11335, float v11337,
    uint v11338, float inv798)
{
    ShadeFirstLayerResult result;
    bool v11343 = 0.0f < v798;
    precise float v11346 = v641 - v634;
    uint v11347 = select(v2247, 0x3f800000u, v11317);
    bool v11348 = 0.0f < v848;
    float v11350 = select(v2247, (v288 - v179.x), v11332);
    float v11352 = select(v2247, (v289 - v179.y), v530);
    uint v11354 = select(v2247, 0x3f800000u, v11318);
    float v11355 = select(v2247, 1.0f, v11316);
    float v11356 = select(or(v11343, (0.0f > v798)), inv798, 0.0f);
    precise float v11358 = v11346 * v11356;
    float v11360 = select(v2247, max(0.0001f, v11358), v11328);
    uint v11361 = asuint(v11360);
    uint v11362 = select(v2247, 0u, v11320);
    uint v11363 = select(v2247, 0u, v11319);

    uint v15175;
    float v15176;
    uint v15177, v15178, v15179, v15180, v15181, v15182;
    uint v15183, v15184, v15185, v15186;
    float v15187;
    uint v15188, v15189, v15190, v15191, v15192, v15193;
    uint v15194, v15195, v15196, v15197, v15198, v15199;
    uint v15200, v15201, v15202, v15203, v15204, v15205;
    uint v15206, v15207, v15208;
    if ((lightingFlags & 32u) == 0u)
    {
        uint v15173 = select(v2247, 0u, v11315);
        v15175 = v15173;
        v15176 = v11355;
        v15177 = v11347;
        v15178 = v11354;
        v15179 = v11363;
        v15180 = v11362;
        v15181 = v11321;
        v15182 = v11322;
        v15183 = v11323;
        v15184 = v11134;
        v15185 = v11135;
        v15186 = v11136;
        v15187 = v11137;
        v15188 = v11324;
        v15189 = v11325;
        v15190 = v6546;
        v15191 = v11326;
        v15192 = v6548;
        v15193 = v6549;
        v15194 = v11141;
        v15195 = v11142;
        v15196 = v11143;
        v15197 = v11144;
        v15198 = v11145;
        v15199 = v11146;
        v15200 = v11147;
        v15201 = v11148;
        v15202 = v11149;
        v15203 = v11150;
        v15204 = v11151;
        v15205 = v11152;
        v15206 = v11153;
        v15207 = v11154;
        v15208 = v11155;
    }
    else
    {
        // Accumulate local lighting for the first hit.
        uint v11368 = select(v2247, 0u, v11323);
        uint v11370 = select(v2247, 0u, v11363);
        uint v11371 = select(v2247, 0u, v11135);
        float v11372 = mad(v290, v290, mad(v288, v288, (v289 * v289)));
        float v11373 = sqrt(v11372);
        float v11374 = select(v2247, v11373, select(v2247, 0.0f, asfloat(v11315)));
        float4 v11375 = constants0[183u];
        float v11383 = saturate(mad(hitDistance, v11375.x, v11375.y));
        float v11384 = saturate(mad(v11373, v11375.z, v11375.w)) * v11383;
        float v11385 = select(v2247, v11384, v11355);
        uint v11386 = select(v2247, 0x3f800000u, v11347);
        bool v11387 = 0.0f == v11385;
        uint v11388 = select(v2247, 0x3f800000u, v11134);
        uint v11389 = select(v2247, 0x3f800000u, v11362);
        bool v11391 = and(v11348, v3346);
        bool v11393 = select(needsUpdate, or(v11391, select(nearHit, v2399, true)), true);
        uint v11401 = uint(anyInProbe(wave, 24u, (!or(v11387, v11393))));

        uint v14869, v14870, v14871, v14872, v14873, v14874;
        uint v14875, v14876, v14877, v14878;
        float v14879;
        uint v14880, v14881, v14882, v14883, v14884, v14885;
        uint v14886, v14887, v14888, v14889, v14890, v14891;
        uint v14892, v14893, v14894, v14895, v14896, v14897;
        uint v14898, v14899, v14900;
        if (v11401 == 0u)
        {
            v14869 = v11386;
            v14870 = v11354;
            v14871 = v11370;
            v14872 = v11389;
            v14873 = v11321;
            v14874 = v11322;
            v14875 = v11368;
            v14876 = v11388;
            v14877 = v11371;
            v14878 = v11136;
            v14879 = v11137;
            v14880 = v11324;
            v14881 = v11325;
            v14882 = v6546;
            v14883 = v11326;
            v14884 = v6548;
            v14885 = v6549;
            v14886 = v11141;
            v14887 = v11142;
            v14888 = v11143;
            v14889 = v11144;
            v14890 = v11145;
            v14891 = v11146;
            v14892 = v11147;
            v14893 = v11148;
            v14894 = v11149;
            v14895 = v11150;
            v14896 = v11151;
            v14897 = v11152;
            v14898 = v11153;
            v14899 = v11154;
            v14900 = v11155;
        }
        else
        {
            bool v11404 = select(v3346, false, v2246);
            bool v11406 = select(v11387, false, and(needsUpdate, v11404));

            uint v11426;
            float v11427;
            uint v11428, v11429;
            if (v11406)
            {
                uint v11421 = asuint(v288);
                uint v11422 = asuint(v289);
                uint v11424 = select(and(v11348, v2245), v11361, v904);
                v11426 = v11424;
                v11427 = v290;
                v11428 = v11421;
                v11429 = v11422;
            }
            else
            {
                bool v11409 = and(needsUpdate, select(v11348, v11404, v2246));
                bool v11410 = select(v11387, false, v11409);
                uint v11411 = select(v11410, v904, v11370);
                float v11413 = select(v11410, mad(v11360, v798, v290), v11137);
                float v11415 = select(v11410, mad(v11360, v426, v289), v11331);
                uint v11416 = asuint(v11415);
                float v11418 = select(v11410, mad(v11360, v424, v288), v11335);
                uint v11419 = asuint(v11418);
                v11426 = v11411;
                v11427 = v11413;
                v11428 = v11419;
                v11429 = v11416;
            }
            bool v11431 = and(needsUpdate, select(v11348, v11404, v2246));
            bool v11432 = select(v11387, false, v11431);
            float v11438 = mad(v798, v798, mad(v424, v424, (v426 * v426)));
            float v11439 = select(v11432, v11438, asfloat(v11354));
            float v11440 = 4.0f * v11438;
            float v11442 = select(v11432, v11440, asfloat(v11136));
            bool v11443 = 0.0f == v11439;
            float2 v11445 = asfloat(probeData.Load2((600u + dataBias)));
            float4 v11448 = constants0[62u];
            float4 v11451 = constants0[145u];
            float v11454 = v11352 - v11445.y;
            float v11456 = v11350 - v11445.x;
            precise float v11458 = v11451.z + v634;
            float v11460 = v11448.x + v11451.z;
            float v11462 = select(v11432, v11460, asfloat(v11371));
            float v11468 = mad(v11458, v11458, mad(v11456, v11456, (v11454 * v11454)));
            float v11469 = mad(v11458, v798, mad(v11456, v424, (v11454 * v426)));
            float v11470 = v11469 * 2.0f;
            float v11471 = select(v11432, v11470, asfloat(v11321));
            float v11474 = mad((-v11460), v11460, v11468);
            float v11475 = select(v11432, v11474, asfloat(v11388));
            float v11480 = select(v11432, mad(v11470, v11470, (-(v11440 * v11474))), asfloat(v11368));
            float v11483 = ((sqrt(v11468) - v11451.z) - v11448.x) * v11448.z;
            float v11484 = saturate(v11483);
            float v11485 = select(v11432, v11484, asfloat(v11322));
            bool v11487 = select(or((0.0f > v11480), v11443), false, v11432);
            float v11488 = sqrt(v11480);
            float v11492 = rcp((v11439 + v11439));
            float v11493 = select(v11487, v11492, v11480);
            float v11495 = (-v11471) - v11488;
            float v11496 = v11488 - v11471;
            precise float v11497 = v11495 * v11492;
            float v11499 = select((v11495 == 0.0f), 0.0f, v11497);
            float v11500 = select(v11487, v11499, asfloat(select(v11432, 0xbf800000u, v11389)));
            precise float v11501 = v11496 * v11492;
            float v11503 = select((v11496 == 0.0f), 0.0f, v11501);
            float v11504 = select(v11487, v11503, asfloat(select(v11432, 0xbf800000u, v11386)));

            uint v11520;
            float v11521;
            if (and((0.0f >= v11484), v11432))
            {
                uint v11517 = asuint(max(v11500, v11504));
                float v11518 = v11451.w + v11451.w;
                v11520 = v11517;
                v11521 = v11518;
            }
            else
            {
                float v11508 = min(v11500, v11504);
                float v11512 = select((0.0f > v11508), (v11451.w + v11451.w), v11508);
                float v11513 = select(v11432, v11512, v11500);
                uint v11514 = select(v11432, 0u, asuint(v11504));
                v11520 = v11514;
                v11521 = v11513;
            }
            bool v11524 = 0.0f < v11485;
            float v11525 = asfloat(v11426);
            uint v11528 = asuint(select(v11432, min(v11521, v11525), v11521));
            uint v11530 = select(v11432, select(v11524, v11426, v11520), asuint(v11485));
            uint v11531 = select(v11432, 0x3f800000u, v11520);
            uint v11533 = select(v11432, select(v11524, v11528, 0u), asuint(v11471));
            float v11534 = asfloat(v11530);
            float v11536 = select(v11432, min(v11534, v11525), v11534);
            uint v11537 = select(v11432, 0u, v11426);
            float v11538 = asfloat(v11533);
            bool v11539 = v11538 < v11536;
            bool v11540 = or(v11387, v11393);
            uint v11548 = uint(anyInProbe(wave, 28u, (!select(v11539, v11540, true))));

            uint v14835, v14836, v14837, v14838, v14839, v14840;
            uint v14841, v14842, v14843, v14844;
            float v14845;
            uint v14846, v14847, v14848, v14849, v14850, v14851;
            uint v14852, v14853, v14854, v14855, v14856, v14857;
            uint v14858, v14859, v14860, v14861, v14862, v14863;
            uint v14864, v14865, v14866;
            if (v11548 == 0u)
            {
                uint v14824 = asuint(v11439);
                uint v14825 = asuint(v11442);
                uint v14829 = select(v11432, 0u, asuint(v11493));
                uint v14830 = asuint(v11536);
                uint v14831 = select(v11432, 0x3f800000u, v11528);
                uint v14832 = select(v11432, 0x3f800000u, asuint(v11475));
                uint v14833 = select(v11432, 0u, asuint(v11462));
                v14835 = v11531;
                v14836 = v14824;
                v14837 = v11537;
                v14838 = v14831;
                v14839 = v11533;
                v14840 = v14830;
                v14841 = v14829;
                v14842 = v14832;
                v14843 = v14833;
                v14844 = v14825;
                v14845 = v11427;
                v14846 = v11428;
                v14847 = v11429;
                v14848 = v6546;
                v14849 = v11326;
                v14850 = v6548;
                v14851 = v6549;
                v14852 = v11141;
                v14853 = v11142;
                v14854 = v11143;
                v14855 = v11144;
                v14856 = v11145;
                v14857 = v11146;
                v14858 = v11147;
                v14859 = v11148;
                v14860 = v11149;
                v14861 = v11150;
                v14862 = v11151;
                v14863 = v11152;
                v14864 = v11153;
                v14865 = v11154;
                v14866 = v11155;
            }
            else
            {
                ApplyFirstVolumesResult applyFirstVolumesResult = applyFirstVolumes(
                    wave, dispatchWords, v179, v424, v426, exposure, needsUpdate, inactive, v769, nearHit, recordDescriptor,
                    useRecordBias, lightRecords, v798, v905, v926, v1980, v2398, v3346, v6546, v6548, v6549, v11141,
                    v11142, v11143, v11144, v11145, v11146, v11147, v11148, v11149, v11150, v11151, v11152,
                    v11153, v11154, v11155, v11156, v11157, v11158, v11159, v11160, v11161, v11162, v11163,
                    v11164, v11165, v11327, v11348, v11385, v11387, v11391, v11427, v11428, v11429, v11432,
                    v11439, v11442, v11443, v11445, v11448, v11451, v11462, v11475, v11492, v11493, v11521,
                    v11531, v11533, v11536, v11537, v11538, v11539, v11540);
                v14835 = applyFirstVolumesResult.v14835;
                v14836 = applyFirstVolumesResult.v14836;
                v14837 = applyFirstVolumesResult.v14837;
                v14838 = applyFirstVolumesResult.v14838;
                v14839 = applyFirstVolumesResult.v14839;
                v14840 = applyFirstVolumesResult.v14840;
                v14841 = applyFirstVolumesResult.v14841;
                v14842 = applyFirstVolumesResult.v14842;
                v14843 = applyFirstVolumesResult.v14843;
                v14844 = applyFirstVolumesResult.v14844;
                v14845 = applyFirstVolumesResult.v14845;
                v14846 = applyFirstVolumesResult.v14846;
                v14847 = applyFirstVolumesResult.v14847;
                v14848 = applyFirstVolumesResult.v14848;
                v14849 = applyFirstVolumesResult.v14849;
                v14850 = applyFirstVolumesResult.v14850;
                v14851 = applyFirstVolumesResult.v14851;
                v14852 = applyFirstVolumesResult.v14852;
                v14853 = applyFirstVolumesResult.v14853;
                v14854 = applyFirstVolumesResult.v14854;
                v14855 = applyFirstVolumesResult.v14855;
                v14856 = applyFirstVolumesResult.v14856;
                v14857 = applyFirstVolumesResult.v14857;
                v14858 = applyFirstVolumesResult.v14858;
                v14859 = applyFirstVolumesResult.v14859;
                v14860 = applyFirstVolumesResult.v14860;
                v14861 = applyFirstVolumesResult.v14861;
                v14862 = applyFirstVolumesResult.v14862;
                v14863 = applyFirstVolumesResult.v14863;
                v14864 = applyFirstVolumesResult.v14864;
                v14865 = applyFirstVolumesResult.v14865;
                v14866 = applyFirstVolumesResult.v14866;
            }
            v14869 = v14835;
            v14870 = v14836;
            v14871 = v14837;
            v14872 = v14838;
            v14873 = v14839;
            v14874 = v14840;
            v14875 = v14841;
            v14876 = v14842;
            v14877 = v14843;
            v14878 = v14844;
            v14879 = v14845;
            v14880 = v14846;
            v14881 = v14847;
            v14882 = v14848;
            v14883 = v14849;
            v14884 = v14850;
            v14885 = v14851;
            v14886 = v14852;
            v14887 = v14853;
            v14888 = v14854;
            v14889 = v14855;
            v14890 = v14856;
            v14891 = v14857;
            v14892 = v14858;
            v14893 = v14859;
            v14894 = v14860;
            v14895 = v14861;
            v14896 = v14862;
            v14897 = v14863;
            v14898 = v14864;
            v14899 = v14865;
            v14900 = v14866;
        }
        bool v14904 = select(v1969, or(and(v926, (!v769)), inactive), true);

        float v14923;
        uint v14924, v14925, v14926;
        if (v14904)
        {
            v14923 = v11385;
            v14924 = v14869;
            v14925 = v14872;
            v14926 = v14876;
        }
        else
        {
            float4 v14906 = constants0[161u];
            float v14910 = saturate(mad(hitDistance, v14906.x, v14906.y));
            float v14911 = max(0.05f, v14910);
            uint v14914 = asuint((v14911 * asfloat(v14876)));
            uint v14917 = asuint((v14911 * asfloat(v14872)));
            uint v14920 = asuint((v14911 * asfloat(v14869)));
            v14923 = v14911;
            v14924 = v14920;
            v14925 = v14917;
            v14926 = v14914;
        }
        float4 v14927 = constants0[135u];
        bool v14933 = and(nearHit, select(v926, v1980, (!inactive)));
        bool v14934 = and(needsUpdate, v14933);

        float v15127, v15128;
        uint v15129, v15130, v15131, v15132, v15133, v15134;
        uint v15135, v15136, v15137, v15138;
        float v15139;
        uint v15140, v15141, v15142, v15143, v15144;
        if (and((v11374 >= abs(v14927.x)), v14934))
        {
            v15127 = v11374;
            v15128 = v14923;
            v15129 = v14924;
            v15130 = v14870;
            v15131 = v14871;
            v15132 = v14925;
            v15133 = v14873;
            v15134 = v14874;
            v15135 = v14875;
            v15136 = v14926;
            v15137 = v14877;
            v15138 = v14878;
            v15139 = v14879;
            v15140 = v14880;
            v15141 = v14881;
            v15142 = v14882;
            v15143 = v14883;
            v15144 = v14884;
        }
        else
        {
            float v14937 = abs(v424);
            float v14938 = abs(v426);
            float v14939 = abs(v798);
            bool v14942 = and((v14939 >= v14937), (v14939 >= v14938));
            bool v14943 = v14938 >= v14937;
            float v14945 = select(v14942, v798, select(v14943, v426, v424));
            bool v14947 = v798 < 0.0f;
            bool v14948 = v424 < 0.0f;
            float v14951 = select(v14943, v424, select(v14948, v798, v816));
            float v14952 = select(v14942, select(v14947, v805, v424), v14951);
            bool v14954 = v426 < 0.0f;
            float v14955 = -v426;
            float v14957 = select(v14943, select(v14954, v816, v798), v14955);
            float v14959 = asfloat(v14873);
            float v14961 = rcp(abs((v14945 * 2.0f)));
            float v14962 = asfloat(v14874);
            float v14966 = select(v14943, select(v14954, 3.0f, 2.0f), select(v14948, 1.0f, 0.0f));
            float v14967 = select(v14942, select(v14947, 5.0f, 4.0f), v14966);
            float v14968 = select(v14934, v14967, v14923);
            precise float v14969 = v14952 * v14961;
            float v14971 = select(v14934, (v14969 + 1.5f), asfloat(v14870));
            precise float v14972 = select(v14942, v14955, v14957) * v14961;
            float v14974 = select(v14934, (v14972 + 1.5f), v11374);
            float v14975 = mad(v14971, 2.0f, -3.0f);
            float v14976 = mad(v14974, 2.0f, -3.0f);
            float v14977 = -v14975;
            float v14978 = -v14976;
            uint v14979 = uint(v14968);
            bool v14980 = v14979 == 1u;
            bool v14982 = v14979 == 2u;
            bool v14983 = v14979 == 3u;
            bool v14985 = v14979 == 4u;
            float v14987 = select(or(v14985, or(v14983, v14982)), v14975, select(v14980, -1.0f, 1.0f));
            bool v14988 = v14979 == 5u;
            float v14989 = select(v14988, v14977, v14987);
            float v14991 = select(v14983, -1.0f, select(v14982, 1.0f, v14978));
            float v14993 = select(v14982, v14976, select(v14980, v14975, v14977));
            float v14995 = select(v14985, 1.0f, select(v14983, v14978, v14993));
            float v14996 = select(v14988, -1.0f, v14995);
            float4 v14997 = cube26.SampleLevel(filter2, float3(v14989, v14991, v14996), 0.0f);
            float v15003 = select(v14934, v14997.y, v14879);
            uint4 v15004 = roots[2u];
            float2 v15009 = asfloat(probeData.Load2((600u + ((v15004.y >> 24u) & 12u))));
            float4 v15012 = constants0[145u];
            float4 v15014 = constants0[62u];
            float v15017 = v11352 - v15009.y;
            float v15018 = v824 - v15009.y;
            float v15019 = v11350 - v15009.x;
            float v15021 = select(v14934, v15019, asfloat(v14881));
            float v15022 = v815 - v15009.x;
            float v15024 = select(v14934, v15022, asfloat(v14882));
            precise float v15025 = v15012.z + v634;
            float v15027 = select(v14934, v15025, asfloat(v14883));
            float v15030 = v15012.z + v811;
            float v15032 = select(v14934, v15030, asfloat(v14884));
            float v15040 = mad(v15025, v15025, mad(v15019, v15019, (v15017 * v15017)));
            float v15041 = mad(v15030, v15030, mad(v15022, v15022, (v15018 * v15018)));
            float v15048 = ((sqrt(v15040) - v15012.z) - v15014.x) * v15014.z;
            float v15051 = ((sqrt(v15041) - v15012.z) - v15014.x) * v15014.z;
            bool v15054 = 0.0f < select(v14934, saturate(v15048), v14959);
            bool v15055 = 0.0f < select(v14934, saturate(v15051), v14962);
            float v15056 = asfloat(select(v14934, asuint(v14997.x), v14878));
            float v15058 = select(v14934, (exposure * v15056), v14959);
            float v15060 = select(v14934, (exposure * v14997.y), v14962);
            float v15062 = select(v14934, (exposure * v14997.z), v15056);
            bool v15065 = select(v15055, or(v15054, v14904), select(v15054, v14904, true));

            float v15107, v15108;
            uint v15109, v15110, v15111, v15112, v15113, v15114;
            uint v15115;
            float v15116;
            uint v15117, v15118;
            if (v15065)
            {
                uint v15102 = asuint(v14971);
                uint v15104 = select(v14934, asuint(v14997.z), v14880);
                uint v15105 = asuint(v15021);
                v15107 = v14974;
                v15108 = v14968;
                v15109 = v14924;
                v15110 = v15102;
                v15111 = v14871;
                v15112 = v14925;
                v15113 = v14875;
                v15114 = v14926;
                v15115 = v14877;
                v15116 = v15003;
                v15117 = v15104;
                v15118 = v15105;
            }
            else
            {
                float4 v15067 = cube27.SampleLevel(filter2, float3(v14989, v14991, v14996), 0.0f);
                uint v15070 = asuint(v15067.y);
                uint v15072 = asuint(v15067.z);
                float v15073 = asfloat(v14871);
                float v15074 = mad(v15067.x, v15073, v15058);
                float v15076 = asfloat(v14926);
                float v15079 = asfloat(v14877);
                float v15080 = mad(v15067.y, v15079, v15060);
                float v15082 = asfloat(v14925);
                float v15085 = asfloat(v14875);
                uint v15087 = asuint(mad(v15067.z, v15085, v15062));
                float v15088 = asfloat(v14924);
                uint v15092 = asuint((v15067.x * v15076));
                uint v15094 = asuint((v15067.y * v15082));
                bool v15095 = and(v15054, v14934);
                uint v15096 = select(v15095, asuint(v15074), asuint(mad(v15058, v15076, v15073)));
                uint v15097 = select(v15095, asuint(v15080), asuint(mad(v15060, v15082, v15079)));
                uint v15098 = select(v15095, v15087, asuint(mad(v15062, v15088, v15085)));
                uint v15100 = asuint((v15067.z * v15088));
                v15107 = v15074;
                v15108 = v15080;
                v15109 = v15100;
                v15110 = v15087;
                v15111 = v15096;
                v15112 = v15094;
                v15113 = v15098;
                v15114 = v15092;
                v15115 = v15097;
                v15116 = v15067.x;
                v15117 = v15070;
                v15118 = v15072;
            }
            uint v15119 = asuint(v15024);
            uint v15120 = asuint(v15027);
            uint v15121 = asuint(v15032);
            uint v15122 = asuint(v15058);
            uint v15123 = asuint(v15060);
            uint v15124 = asuint(v15062);
            v15127 = v15107;
            v15128 = v15108;
            v15129 = v15109;
            v15130 = v15110;
            v15131 = v15111;
            v15132 = v15112;
            v15133 = v15122;
            v15134 = v15123;
            v15135 = v15113;
            v15136 = v15114;
            v15137 = v15115;
            v15138 = v15124;
            v15139 = v15116;
            v15140 = v15117;
            v15141 = v15118;
            v15142 = v15119;
            v15143 = v15120;
            v15144 = v15121;
        }
        float v15145 = asfloat(v15132);
        float v15150 = asfloat(v15129);
        float v15152 = asfloat(v15131);
        uint v15155 = asuint(select(v14934, (v15152 * v4332), v15152));
        float v15158 = select(v14934, (asfloat(v15137) * v4332), v15145);
        uint v15159 = asuint(v15158);
        float v15162 = select(v14934, (asfloat(v15135) * v4332), v15127);
        uint v15163 = asuint(v15162);
        float v15165 = select(v14934, mad((-1.0f + asfloat(v15136)), v4332, 1.0f), v15128);
        float v15167 = select(v14934, mad((-1.0f + v15145), v4332, 1.0f), asfloat(v15130));
        uint v15168 = asuint(v15167);
        float v15170 = select(v14934, mad((-1.0f + v15150), v4332, 1.0f), v15150);
        uint v15171 = asuint(v15170);
        v15175 = v15163;
        v15176 = v15165;
        v15177 = v15171;
        v15178 = v15168;
        v15179 = v15155;
        v15180 = v15159;
        v15181 = v15133;
        v15182 = v15134;
        v15183 = v15135;
        v15184 = v15136;
        v15185 = v15137;
        v15186 = v15138;
        v15187 = v15139;
        v15188 = v15140;
        v15189 = v15141;
        v15190 = v15142;
        v15191 = v15143;
        v15192 = v15144;
        v15193 = v14885;
        v15194 = v14886;
        v15195 = v14887;
        v15196 = v14888;
        v15197 = v14889;
        v15198 = v14890;
        v15199 = v14891;
        v15200 = v14892;
        v15201 = v14893;
        v15202 = v14894;
        v15203 = v14895;
        v15204 = v14896;
        v15205 = v14897;
        v15206 = v14898;
        v15207 = v14899;
        v15208 = v14900;
    }

    // Resolve the remaining light lists for this surface.
    bool v15209 = !inactive;
    bool v15210 = select(v926, v1980, v15209);
    bool v15211 = and(nearHit, v15210);
    bool v15212 = and(needsUpdate, v15211);
    uint v15213 = select(v15212, 0u, v15181);
    uint v15214 = select(v15212, 0x3f800000u, v15183);
    uint v15215 = select(v15212, 0u, v15184);
    uint v15217 = select(v15212, 0x3f800000u, v15182);
    bool v15218 = ((lightingFlags >> 22u) & 1u) == 1u;
    uint v15219 = select(v15212, 0x3f800000u, v2107);
    uint v15220 = select(v15212, 0u, v15185);
    bool v15221 = !v769;
    bool v15223 = or(and(v926, v15221), inactive);
    bool v15224 = or(v11348, v3346);
    bool v15225 = and(v15218, needsUpdate);
    bool v15228 = select(and(and(v15225, v15224), nearHit), v15223, true);
    bool v15242 = select(v3346, false, v15211);
    bool v15243 = and(needsUpdate, v15242);
    bool v15244 = and(v11348, v15243);
    bool v15245 = and(v15218, v15244);
    uint lightVotes15239 = votePair(wave, 60u, (!v15228), v15245);

    float v17261, v17262, v17263;
    uint v17264, v17265, v17266, v17267, v17268, v17269;
    uint v17270;
    float v17271;
    uint v17272, v17273, v17274, v17275, v17276, v17277;
    uint v17278, v17279, v17280, v17281, v17282, v17283;
    uint v17284, v17285, v17286, v17287, v17288, v17289;
    uint v17290, v17291, v17292;
    if ((lightVotes15239 & 1u) == 0u)
    {
        v17261 = v11352;
        v17262 = v11350;
        v17263 = v11360;
        v17264 = v15219;
        v17265 = v15213;
        v17266 = v15217;
        v17267 = v15214;
        v17268 = v15215;
        v17269 = v15220;
        v17270 = v15186;
        v17271 = v15187;
        v17272 = v15188;
        v17273 = v15189;
        v17274 = v15190;
        v17275 = v15191;
        v17276 = v15192;
        v17277 = v15193;
        v17278 = v15194;
        v17279 = v15195;
        v17280 = v15196;
        v17281 = v15197;
        v17282 = v15198;
        v17283 = v15199;
        v17284 = v15200;
        v17285 = v15201;
        v17286 = v15202;
        v17287 = v15203;
        v17288 = v15204;
        v17289 = v15205;
        v17290 = v15206;
        v17291 = v15207;
        v17292 = v15208;
    }
    else
    {
        uint v15265, v15266;
        if (v15245)
        {
            uint v15260 = select(v15210, v11361, 0u);
            uint v15263 = select(v15210, asuint(max(0.0001f, (hitDistance - v11360))), 0u);
            v15265 = v15260;
            v15266 = v15263;
        }
        else
        {
            bool v15249 = select(v11348, v15211, and(v645, and(v644, v15211)));
            bool v15251 = and(v15218, and(needsUpdate, v15249));
            float v15253 = select(v15251, min(hitDistance, v11360), v11360);
            uint v15254 = asuint(v15253);
            uint v15256 = select(v15251, select(v11343, v15254, v904), v15219);
            uint v15257 = select(v15251, 0u, v15254);
            v15265 = v15257;
            v15266 = v15256;
        }
        bool v15268 = and(v645, and(v644, v15211));
        bool v15270 = and(needsUpdate, select(v11348, v15211, v15268));
        bool v15271 = and(v15218, v15270);
        float v15272 = asfloat(v15265);
        float v15274 = select(v15271, (v15272 * v798), v15187);
        float v15276 = select(v15271, mad(v15272, v424, v11350), v11350);
        float v15278 = select(v15271, mad(v15272, v426, v11352), v11352);
        uint4 v15279 = asuint(constants0[115u]);
        uint4 v15284 = asuint(constants0[116u]);
        uint v15288 = select(v15271, v15279.z, v15265);
        uint v15289 = select(v15271, v15279.y, v15213);
        uint v15290 = select(v15271, v15284.z, v15215);
        uint v15291 = select(v15271, v15284.y, v15214);
        uint v15292 = select(v15271, v15284.x, v15220);
        uint v15293 = select(v15271, v15279.x, v15217);

        uint v15460, v15461, v15462, v15463, v15464, v15465;
        uint v15466, v15467, v15468, v15469, v15470, v15471;
        uint v15472, v15473, v15474, v15475, v15476, v15477;
        uint v15478, v15479;
        if ((v15279.w & 8u) == 0u)
        {
            v15460 = v15288;
            v15461 = v15289;
            v15462 = v15293;
            v15463 = v15291;
            v15464 = v15290;
            v15465 = v15292;
            v15466 = v15186;
            v15467 = v15188;
            v15468 = v15189;
            v15469 = v15190;
            v15470 = v15191;
            v15471 = v15192;
            v15472 = v15193;
            v15473 = v15194;
            v15474 = v15195;
            v15475 = v15196;
            v15476 = v15197;
            v15477 = v15198;
            v15478 = v15199;
            v15479 = v15200;
        }
        else
        {
            float4 v15297 = constants4[0u];
            float4 v15302 = constants4[1u];
            float v15308 = asfloat(v15288);
            float v15309 = v15276 - v15302.x;
            float v15312 = asfloat(v15292);
            float v15313 = v15276 - v15297.x;
            float v15314 = asfloat(v15186);
            precise float v15323 = v15309 * rcp(v15302.z);
            float v15326 = select(v15271, select((v15309 == 0.0f), 0.0f, v15323), v15308);
            float v15327 = mad(-0.5f, v15302.w, v15278) - v15302.y;
            uint v15329 = asuint(select(v15271, v15327, asfloat(v15200)));
            float v15333 = mad((-(v15278 - v15302.y)), rcp(v15302.w), 1.0f);
            float v15334 = select(v15271, v15333, v15312);
            precise float v15335 = v15313 * rcp(v15297.z);
            float v15338 = select(v15271, select((v15313 == 0.0f), 0.0f, v15335), v15314);
            float v15340 = mad((-(v15278 - v15297.y)), rcp(v15297.w), 1.0f);
            float v15341 = asfloat(v15196);
            float v15342 = select(v15271, v15340, v15341);
            float4 v15343 = image30.SampleLevel(filter2, float2(v15326, v15334), 0.0f);
            float4 v15348 = image29.SampleLevel(filter2, float2(v15338, v15342), 0.0f);
            float4 v15359 = image31.SampleLevel(filter2, float2(v15326, v15334), 0.0f);
            uint v15368 = select(v15271, asuint(v15359.x), v15192);
            uint v15369 = select(v15271, asuint(v15359.y), v15193);
            uint v15370 = select(v15271, asuint(v15359.z), v15194);
            uint v15371 = select(v15271, asuint(v15359.w), v15195);
            float4 v15372 = image28.SampleLevel(filter2, float2(v15338, v15342), 0.0f);
            uint v15381 = select(v15271, asuint(v15372.z), v15198);
            uint v15382 = select(v15271, asuint(v15372.w), v15199);
            float v15389 = abs((mad(-0.5f, v15302.z, v15276) - v15302.x));
            precise float v15390 = v15389 * rcp((v15302.z * 0.5f));
            float v15393 = saturate(select((v15389 == 0.0f), 0.0f, v15390));
            float v15394 = abs(v15327);
            precise float v15395 = v15394 * rcp((v15302.w * 0.5f));
            float v15398 = saturate(select((v15394 == 0.0f), 0.0f, v15395));
            float v15402 = saturate((5.0000005f * (-0.8f + max(v15393, v15398))));
            float v15405 = (v15402 * v15402) * mad(-2.0f, v15402, 3.0f);
            float v15407 = asfloat(select(v15271, asuint(v15348.z), v15190));
            float v15409 = asfloat(select(v15271, asuint(v15348.y), v15189));
            float v15411 = asfloat(select(v15271, asuint(v15348.w), v15191));
            float v15414 = asfloat(select(v15271, asuint(v15372.y), v15197));
            float v15415 = v15414 - v15359.y;
            uint v15417 = asuint(select(v15271, v15415, v15411));
            float v15418 = v15372.z - v15359.z;
            uint v15420 = asuint(select(v15271, v15418, v15341));
            float v15421 = v15372.w - v15359.w;
            uint v15423 = asuint(select(v15271, v15421, v15414));
            float v15426 = mad(v15405, (v15411 - v15343.w), v15343.w);
            float v15428 = mad(v15405, (v15372.x - v15359.x), v15359.x);
            uint v15430 = asuint(select(v15271, v15428, v15314));
            float v15431 = mad(v15405, v15415, v15359.y);
            uint v15433 = asuint(select(v15271, v15431, asfloat(v15188)));
            float v15434 = mad(v15405, v15421, v15359.w);
            uint v15436 = asuint(select(v15271, v15434, v15409));
            float v15437 = mad(v15405, v15418, v15359.z);
            uint v15439 = asuint(select(v15271, v15437, v15407));
            float v15440 = mad(v15405, (v15348.x - v15343.x), v15343.x) * v15426;
            uint v15442 = asuint(select(v15271, v15440, asfloat(v15293)));
            float v15443 = mad(v15405, (v15409 - v15343.y), v15343.y) * v15426;
            uint v15445 = asuint(select(v15271, v15443, asfloat(v15289)));
            float v15446 = mad(v15405, (v15407 - v15343.z), v15343.z) * v15426;
            uint v15448 = asuint(select(v15271, v15446, v15308));
            uint v15451 = asuint(select(v15271, (v15428 * v15434), v15312));
            float v15453 = select(v15271, (v15431 * v15434), asfloat(v15291));
            uint v15454 = asuint(v15453);
            float v15456 = select(v15271, (v15437 * v15434), asfloat(v15290));
            uint v15457 = asuint(v15456);
            v15460 = v15448;
            v15461 = v15445;
            v15462 = v15442;
            v15463 = v15454;
            v15464 = v15457;
            v15465 = v15451;
            v15466 = v15430;
            v15467 = v15433;
            v15468 = v15436;
            v15469 = v15439;
            v15470 = v15417;
            v15471 = v15368;
            v15472 = v15369;
            v15473 = v15370;
            v15474 = v15371;
            v15475 = v15420;
            v15476 = v15423;
            v15477 = v15381;
            v15478 = v15382;
            v15479 = v15329;
        }

        uint v15515, v15516, v15517, v15518, v15519, v15520;
        if ((v15279.w & 40u) != 40u)
        {
            v15515 = v15460;
            v15516 = v15461;
            v15517 = v15462;
            v15518 = v15463;
            v15519 = v15464;
            v15520 = v15465;
        }
        else
        {
            float v15484 = asfloat(v15462);
            float v15486 = select(v15271, (asfloat(v15279.x) * v15484), v15484);
            uint v15487 = asuint(v15486);
            float v15489 = asfloat(v15461);
            float v15491 = select(v15271, (asfloat(v15279.y) * v15489), v15489);
            uint v15492 = asuint(v15491);
            float v15494 = asfloat(v15460);
            float v15496 = select(v15271, (asfloat(v15279.z) * v15494), v15494);
            uint v15497 = asuint(v15496);
            float v15499 = asfloat(v15465);
            float v15501 = select(v15271, (asfloat(v15284.x) * v15499), v15499);
            uint v15502 = asuint(v15501);
            float v15504 = asfloat(v15463);
            float v15506 = select(v15271, (asfloat(v15284.y) * v15504), v15504);
            uint v15507 = asuint(v15506);
            float v15509 = asfloat(v15464);
            float v15511 = select(v15271, (asfloat(v15284.z) * v15509), v15509);
            uint v15512 = asuint(v15511);
            v15515 = v15497;
            v15516 = v15492;
            v15517 = v15487;
            v15518 = v15507;
            v15519 = v15512;
            v15520 = v15502;
        }

        uint v15583, v15584, v15585, v15586, v15587, v15588;
        uint v15589, v15590, v15591, v15592, v15593, v15594;
        if ((v15279.w & 16u) == 0u)
        {
            v15583 = v15515;
            v15584 = v15516;
            v15585 = v15517;
            v15586 = v15518;
            v15587 = v15519;
            v15588 = v15520;
            v15589 = v15466;
            v15590 = v15467;
            v15591 = v15468;
            v15592 = v15469;
            v15593 = v15470;
            v15594 = v15471;
        }
        else
        {
            float4 v15524 = constants0[112u];
            float4 v15529 = constants0[113u];
            float v15533 = asfloat(v15517);
            float v15534 = v15524.x - v15533;
            uint v15537 = asuint(select(v15271, v15534, asfloat(v15466)));
            float v15538 = asfloat(v15516);
            float v15539 = v15524.y - v15538;
            uint v15542 = asuint(select(v15271, v15539, asfloat(v15467)));
            float v15543 = asfloat(v15515);
            float v15544 = v15524.z - v15543;
            uint v15547 = asuint(select(v15271, v15544, asfloat(v15468)));
            float v15548 = asfloat(v15520);
            float v15549 = v15529.x - v15548;
            uint v15552 = asuint(select(v15271, v15549, asfloat(v15469)));
            float v15553 = asfloat(v15518);
            float v15554 = v15529.y - v15553;
            uint v15557 = asuint(select(v15271, v15554, asfloat(v15470)));
            float v15558 = asfloat(v15519);
            float v15559 = v15529.z - v15558;
            uint v15562 = asuint(select(v15271, v15559, asfloat(v15471)));
            float v15564 = select(v15271, mad(v15524.w, v15534, v15533), v15533);
            uint v15565 = asuint(v15564);
            float v15567 = select(v15271, mad(v15524.w, v15539, v15538), v15538);
            uint v15568 = asuint(v15567);
            float v15570 = select(v15271, mad(v15524.w, v15544, v15543), v15543);
            uint v15571 = asuint(v15570);
            float v15573 = select(v15271, mad(v15524.w, v15549, v15548), v15548);
            uint v15574 = asuint(v15573);
            float v15576 = select(v15271, mad(v15524.w, v15554, v15553), v15553);
            uint v15577 = asuint(v15576);
            float v15579 = select(v15271, mad(v15524.w, v15559, v15558), v15558);
            uint v15580 = asuint(v15579);
            v15583 = v15571;
            v15584 = v15568;
            v15585 = v15565;
            v15586 = v15577;
            v15587 = v15580;
            v15588 = v15574;
            v15589 = v15537;
            v15590 = v15542;
            v15591 = v15547;
            v15592 = v15552;
            v15593 = v15557;
            v15594 = v15562;
        }
        uint v15595 = select(v15271, 0u, v15590);
        float v15598 = select(v15271, (v179.y + v15278), asfloat(v15589));
        float v15599 = asfloat(v15588);
        float v15600 = asfloat(v15585);
        float v15602 = select(v15271, max(v15599, v15600), v15599);
        float v15603 = asfloat(v15586);
        float v15604 = asfloat(v15584);
        float v15606 = select(v15271, max(v15603, v15604), v15603);
        float v15607 = asfloat(v15587);
        float v15608 = asfloat(v15583);
        float v15610 = select(v15271, max(v15607, v15608), v15607);
        float v15612 = select(v15271, (v179.x + v15276), v15276);
        float v15614 = select(v15271, (v15274 + v290), v15274);
        float v15617 = select(and(v645, and(v644, v15209)), -1.0f, 1.0f);
        float v15618 = select(v15271, v15617, v15278);
        uint v15619 = select(v15271, 0u, v15591);
        uint v15620 = select(v15271, 0u, v15592);

        uint v17114, v17115, v17116, v17117, v17118, v17119;
        uint v17120, v17121, v17122, v17123, v17124, v17125;
        uint v17126, v17127, v17128, v17129, v17130, v17131;
        uint v17132, v17133, v17134;
        if ((lightVotes15239 & 2u) != 0u)
        {
            v17114 = v15595;
            v17115 = v15619;
            v17116 = v15620;
            v17117 = v15593;
            v17118 = v15594;
            v17119 = v15472;
            v17120 = v15473;
            v17121 = v15474;
            v17122 = v15475;
            v17123 = v15476;
            v17124 = v15477;
            v17125 = v15478;
            v17126 = v15479;
            v17127 = v15201;
            v17128 = v15202;
            v17129 = v15203;
            v17130 = v15204;
            v17131 = v15205;
            v17132 = v15206;
            v17133 = v15207;
            v17134 = v15208;
        }
        else
        {
            uint4 v15629 = roots[2u];
            uint v15632 = (v15629.y >> 24u) & 12u;
            float3 v15634 = asfloat(probeData.Load3((1756u + v15632)));
            float3 v15639 = asfloat(probeData.Load3((1784u + v15632)));
            float v15644 = select(v15271, (v15612 - v15634.x), asfloat(v15620));
            uint v15645 = asuint(v15644);
            float v15648 = select(v15271, (v15598 - v15634.y), asfloat(v15619));
            uint v15649 = asuint(v15648);
            float v15652 = select(v15271, (v15614 - v15634.z), asfloat(v15595));
            uint v15653 = asuint(v15652);
            float v15654 = 0.03125f * v15639.x;
            float v15656 = select(v15271, v15654, asfloat(v15473));
            uint v15659 = select(v15271, (0x7fffffffu & v15649), v15594);
            float v15662 = asfloat(v15659);
            float v15665 = max(max(asfloat((0x7fffffffu & v15645)), v15662), asfloat((0x7fffffffu & v15653)));
            float v15670 = mad(v15614, v15614, mad(v15612, v15612, (v15598 * v15598)));
            float v15673 = select(v15271, sqrt(v15670), asfloat(v15474));
            uint v15674 = uint(log2((v15639.z * v15665)));
            uint v15675 = select(v15271, v15674, v15593);
            float v15680 = select(v15271, (v15654 * float((1u << (v15674 & 31u)))), v15662);
            bool v15684 = and(and(and((6u > v15675), v15225), v15224), nearHit);
            bool v15685 = select(v15684, v15223, true);

            uint v15721, v15722, v15723, v15724, v15725, v15726;
            if (v15685)
            {
                uint v15718 = asuint(v15680);
                uint v15719 = select(v15271, 0xffffffffu, v15472);
                v15721 = v15653;
                v15722 = v15649;
                v15723 = v15645;
                v15724 = v15675;
                v15725 = v15718;
                v15726 = v15719;
            }
            else
            {
                float v15687 = rcp(v15680);
                uint v15688 = asuint(v15687);
                precise float v15689 = v15644 * v15687;
                precise float v15692 = v15648 * v15687;
                precise float v15695 = v15652 * v15687;
                float v15698 = mad(select((v15644 == 0.0f), 0.0f, v15689), 0.5f, 0.5f);
                float v15699 = mad(select((v15648 == 0.0f), 0.0f, v15692), 0.5f, 0.5f);
                float v15700 = mad(select((v15652 == 0.0f), 0.0f, v15695), 0.5f, 0.5f);
                float v15704 = float(int(lightGridSize));
                uint v15705 = lightGridSize * v15675;
                uint v15711 = uint((v15704 * v15700));
                uint v15713 = (v15705 + uint((v15704 * v15698))) * lightGridSize;
                uint v15715 = (v15713 + uint((v15704 * v15699))) * lightGridSize;
                uint v15716 = v15715 + v15711;
                v15721 = v15711;
                v15722 = v15715;
                v15723 = v15713;
                v15724 = v15705;
                v15725 = v15688;
                v15726 = v15716;
            }
            bool v15727 = 0xffffffffu != v15726;
            uint v15728 = v15726 << 3u;
            uint v15730 = select(v15271, select(v15727, v15728, 0xffffffffu), v15724);
            bool v15733 = and(and(and(v15727, v15225), v15224), nearHit);
            bool v15734 = select(v15733, v15223, true);

            uint v15757, v15758, v15759, v15760, v15761;
            if (v15734)
            {
                uint v15752 = select(v15271, 0u, v15725);
                uint v15753 = select(v15271, v15728, v15721);
                uint v15754 = select(v15271, 0u, v15726);
                uint v15755 = select(v15271, 0u, asuint(v15656));
                v15757 = v15753;
                v15758 = v15722;
                v15759 = v15752;
                v15760 = v15754;
                v15761 = v15755;
            }
            else
            {
                float4 v15737 = values10[min(v15730, 0x07ffffffu)];
                uint v15739 = asuint(v15737.x);
                uint v15740 = 0xffffff7fu & v15739;
                uint v15741 = 255u & v15739;
                uint v15742 = 0xffffff00u & v15739;
                bool v15744 = select(v926, v1980, true);
                bool v15747 = select(v11348, v15744, and(v645, and(v644, v15744)));
                uint v15749 = select(and((0u != v15740), v15747), 1u, 0u);
                v15757 = v15739;
                v15758 = v15740;
                v15759 = v15742;
                v15760 = v15741;
                v15761 = v15749;
            }
            uint v15762 = select(v15271, 0u, v15757);
            uint v15763 = select(v15271, 0u, v15758);
            uint v15764 = select(v15271, 0u, v15723);
            bool v15765 = 0u != v15761;
            bool v15768 = and(and(and(v15765, v15225), v15224), nearHit);
            uint v15776 = uint(anyInProbe(wave, 68u, (!select(v15768, v15223, true))));

            uint v17094, v17095, v17096, v17097, v17098, v17099;
            uint v17100, v17101, v17102, v17103, v17104, v17105;
            uint v17106, v17107, v17108, v17109, v17110, v17111;
            if (v15776 == 0u)
            {
                uint v17092 = asuint(v15673);
                v17094 = v15762;
                v17095 = v15763;
                v17096 = v15764;
                v17097 = v15761;
                v17098 = v17092;
                v17099 = v15475;
                v17100 = v15476;
                v17101 = v15477;
                v17102 = v15478;
                v17103 = v15479;
                v17104 = v15201;
                v17105 = v15202;
                v17106 = v15203;
                v17107 = v15204;
                v17108 = v15205;
                v17109 = v15206;
                v17110 = v15207;
                v17111 = v15208;
            }
            else
            {
                ScanFirstLightListResult scanFirstLightListResult = scanFirstLightList(
                    wave, dispatchWords, v15201, v15202, v15203, v15204, v15205, v15206, v15207, v15208, v15271,
                    v15475, v15476, v15477, v15478, v15479, v15598, v15612, v15614, v15673, v15730, v15759,
                    v15760, v15761, v15762, v15763, v15764, v15765);
                v17094 = scanFirstLightListResult.v17094;
                v17095 = scanFirstLightListResult.v17095;
                v17096 = scanFirstLightListResult.v17096;
                v17097 = scanFirstLightListResult.v17097;
                v17098 = scanFirstLightListResult.v17098;
                v17099 = scanFirstLightListResult.v17099;
                v17100 = scanFirstLightListResult.v17100;
                v17101 = scanFirstLightListResult.v17101;
                v17102 = scanFirstLightListResult.v17102;
                v17103 = scanFirstLightListResult.v17103;
                v17104 = scanFirstLightListResult.v17104;
                v17105 = scanFirstLightListResult.v17105;
                v17106 = scanFirstLightListResult.v17106;
                v17107 = scanFirstLightListResult.v17107;
                v17108 = scanFirstLightListResult.v17108;
                v17109 = scanFirstLightListResult.v17109;
                v17110 = scanFirstLightListResult.v17110;
                v17111 = scanFirstLightListResult.v17111;
            }
            v17114 = v17094;
            v17115 = v17095;
            v17116 = v17096;
            v17117 = v15730;
            v17118 = v15759;
            v17119 = v15760;
            v17120 = v17097;
            v17121 = v17098;
            v17122 = v17099;
            v17123 = v17100;
            v17124 = v17101;
            v17125 = v17102;
            v17126 = v17103;
            v17127 = v17104;
            v17128 = v17105;
            v17129 = v17106;
            v17130 = v17107;
            v17131 = v17108;
            v17132 = v17109;
            v17133 = v17110;
            v17134 = v17111;
        }
        float v17136 = asfloat(v15266);
        float v17137 = min(150.0f, v17136);
        float v17142 = rcp(v15606);
        float v17144 = select(v15271, v17142, asfloat(v17117));
        precise float v17149 = v15600 * rcp(v15602);
        float v17152 = exp2(((-1.442695f * v15602) * v17137));
        float v17153 = select(v15271, v17152, v17136);
        float v17154 = exp2(((-1.442695f * v15610) * v17137));
        float v17155 = select(v15271, v17154, v15606);
        precise float v17156 = v15604 * v17142;
        precise float v17159 = v15608 * rcp(v15610);
        float v17163 = select((v15600 == 0.0f), 0.0f, v17149) * asfloat(v17116);
        float v17164 = exp2(((-1.442695f * v15606) * v17137));
        float v17165 = select(v15271, v17164, v15600);
        precise float v17166 = 1.0f - v17152;
        float v17169 = select((v15604 == 0.0f), 0.0f, v17156) * asfloat(v17115);
        float v17170 = select(v15271, v17169, v15612);
        float v17172 = select((v15608 == 0.0f), 0.0f, v17159) * asfloat(v17114);
        float v17173 = select(v15271, v17172, v15608);
        precise float v17174 = 1.0f - v17154;
        float v17175 = saturate(v17174);
        float v17176 = select(v15271, v17175, v15614);
        float v17178 = select(v15271, (v17163 * saturate(v17166)), v15602);
        precise float v17179 = 1.0f - v17164;
        float v17180 = saturate(v17179);
        float v17181 = select(v15271, v17180, v15598);
        float v17183 = select(v15271, (v17172 * v17175), v15604);
        float v17185 = select(v15271, (v17169 * v17180), v15610);
        bool v17189 = select(and(v645, and(v644, nearHit)), or(inactive, v15221), true);
        bool v17190 = select(v926, v17189, select(v3346, v784, true));
        bool v17192 = or(v11348, select(needsUpdate, v17190, true));
        bool v17193 = select(v15218, v17192, true);

        float v17227, v17228;
        uint v17229, v17230, v17231, v17232;
        if (v17193)
        {
            uint v17222 = asuint(v17153);
            uint v17223 = asuint(v17155);
            uint v17224 = asuint(v17165);
            uint v17225 = asuint(v17181);
            v17227 = v17170;
            v17228 = v17173;
            v17229 = v17222;
            v17230 = v17224;
            v17231 = v17223;
            v17232 = v17225;
        }
        else
        {
            float v17196 = v836 * (-v15618);
            float v17199 = mad(-1.3225f, mad((-v17196), v17196, 1.0f), 1.0f);
            float v17202 = mad(1.15f, v17196, sqrt(v17199));
            uint v17203 = asuint(v17202);
            float v17206 = select((0.0f <= v17199), mad(-1.15f, v798, (v17202 * v15618)), 0.0f);
            float v17210 = select(and((abs(v17206) > 0.0f), v15268), 1.0f, 0.0f);
            precise float v17211 = v17210 * v17153;
            bool v17212 = v17210 == 0.0f;
            uint v17214 = asuint(select(v17212, 0.0f, v17211));
            precise float v17215 = v17210 * v17165;
            uint v17217 = asuint(select(v17212, 0.0f, v17215));
            precise float v17218 = v17210 * v17155;
            uint v17220 = asuint(select(v17212, 0.0f, v17218));
            v17227 = v17210;
            v17228 = v17199;
            v17229 = v17214;
            v17230 = v17217;
            v17231 = v17220;
            v17232 = v17203;
        }
        uint v17233 = asuint(v17144);
        if (and(v15218, and(needsUpdate, v15268)))
        {
            uint v17256 = asuint(v17178);
            uint v17257 = asuint(v17183);
            uint v17258 = asuint(v17185);
            v17261 = v15618;
            v17262 = v17227;
            v17263 = v17228;
            v17264 = v17229;
            v17265 = v17257;
            v17266 = v17230;
            v17267 = v17231;
            v17268 = v17258;
            v17269 = v17256;
            v17270 = v17232;
            v17271 = v17176;
            v17272 = v17114;
            v17273 = v17115;
            v17274 = v17116;
            v17275 = v17233;
            v17276 = v17118;
            v17277 = v17119;
            v17278 = v17120;
            v17279 = v17121;
            v17280 = v17122;
            v17281 = v17123;
            v17282 = v17124;
            v17283 = v17125;
            v17284 = v17126;
            v17285 = v17127;
            v17286 = v17128;
            v17287 = v17129;
            v17288 = v17130;
            v17289 = v17131;
            v17290 = v17132;
            v17291 = v17133;
            v17292 = v17134;
        }
        else
        {
            float v17239 = 1.0f - max(0.0001f, (v15618 * v836));
            float v17240 = v17239 * v17239;
            float v17242 = (v17240 * v17240) * v17239;
            float v17243 = select(v15271, v17242, v15618);
            float v17244 = mad(v17242, -0.98f, 0.98f);
            float v17245 = select(v15271, v17244, v17227);
            uint v17248 = asuint(select(v15271, (v17244 * v17178), v17178));
            uint v17251 = asuint(select(v15271, (v17244 * v17185), v17185));
            uint v17254 = asuint(select(v15271, (v17244 * v17183), v17183));
            v17261 = v17243;
            v17262 = v17245;
            v17263 = v17228;
            v17264 = v17229;
            v17265 = v17254;
            v17266 = v17230;
            v17267 = v17231;
            v17268 = v17251;
            v17269 = v17248;
            v17270 = v17232;
            v17271 = v17176;
            v17272 = v17114;
            v17273 = v17115;
            v17274 = v17116;
            v17275 = v17233;
            v17276 = v17118;
            v17277 = v17119;
            v17278 = v17120;
            v17279 = v17121;
            v17280 = v17122;
            v17281 = v17123;
            v17282 = v17124;
            v17283 = v17125;
            v17284 = v17126;
            v17285 = v17127;
            v17286 = v17128;
            v17287 = v17129;
            v17288 = v17130;
            v17289 = v17131;
            v17290 = v17132;
            v17291 = v17133;
            v17292 = v17134;
        }
    }
    float v17293 = asfloat(v17264);
    float v17294 = asfloat(v15179);
    float v17295 = asfloat(v17269);
    float v17297 = asfloat(v17266);
    float v17298 = asfloat(v15180);
    float v17299 = asfloat(v17268);
    float v17301 = asfloat(v17267);
    float v17302 = asfloat(v15175);
    float v17303 = asfloat(v17265);
    float v17305 = mad(v17295, v15176, v17294);
    uint v17307 = asuint(select(v15212, v17305, v17294));
    float v17308 = asfloat(v15178);
    float v17309 = mad(v17299, v17308, v17298);
    uint v17311 = asuint(select(v15212, v17309, v17298));
    float v17312 = asfloat(v15177);
    float v17313 = mad(v17303, v17312, v17302);
    uint v17315 = asuint(select(v15212, v17313, v17302));
    bool v17319 = and(v645, and(v644, v15209));
    float v17320 = select(v17319, mad(v17293, v17294, v17295), v17305);
    float v17321 = select(v17319, mad(v17297, v17298, v17299), v17309);
    float v17322 = select(v17319, mad(v17301, v17302, v17303), v17313);
    float v17324 = mad((v17308 * v11334), v17297, v17321);
    uint v17326 = asuint(select(v15212, v17324, v17262));
    float v17328 = select(v15212, mad((v17312 * v11337), v17301, v17322), v17263);
    uint v17329 = asuint(v17328);
    float v17330 = mad((v15176 * v11330), v17293, v17320);
    float v17331 = select(v15212, v17330, v17261);
    float v17332 = select(v15212, v17324, v11334);
    uint v17333 = select(v15212, v17329, v11338);
    float v17334 = select(v15212, v17330, v11330);
    result.v17337 = v17331;
    result.v17338 = v17326;
    result.v17339 = v17329;
    result.v17340 = v17333;
    result.v17341 = v17332;
    result.v17342 = v17334;
    result.v17343 = v17264;
    result.v17344 = v17315;
    result.v17345 = v15176;
    result.v17346 = v15177;
    result.v17347 = v15178;
    result.v17348 = v17307;
    result.v17349 = v17311;
    result.v17350 = v17265;
    result.v17351 = v17266;
    result.v17352 = v17267;
    result.v17353 = v17268;
    result.v17354 = v17269;
    result.v17355 = v17270;
    result.v17356 = v17271;
    result.v17357 = v17272;
    result.v17358 = v17273;
    result.v17359 = v17274;
    result.v17360 = v17275;
    result.v17361 = v17276;
    result.v17362 = v17277;
    result.v17363 = v17278;
    result.v17364 = v17279;
    result.v17365 = v17280;
    result.v17366 = v17281;
    result.v17367 = v17282;
    result.v17368 = v17283;
    result.v17369 = v17284;
    result.v17370 = v17285;
    result.v17371 = v17286;
    result.v17372 = v17287;
    result.v17373 = v17288;
    result.v17374 = v17289;
    result.v17375 = v17290;
    result.v17376 = v17291;
    result.v17377 = v17292;
    return result;
}

struct ApplySecondVolumesResult
{
    float v20933, v20934;
    uint v20935, v20936;
    float v20937;
    uint v20938, v20939, v20940, v20941, v20942, v20943, v20944;
    uint v20945, v20946, v20947;
    float v20948;
    uint v20949, v20950, v20951, v20952, v20953, v20954, v20955;
    uint v20956, v20957, v20958, v20959, v20960, v20961, v20962;
    uint v20963, v20964, v20965;
};

ApplySecondVolumesResult applySecondVolumes(
    uint wave, float4 v179, float v424, float v426, float exposure, bool v769, uint recordDescriptor, bool useRecordBias,
    ByteAddressBuffer lightRecords, float v798, bool v905, uint v17534, uint v17535, float v17536,
    uint v17537, uint v17538, uint v17539, uint v17540, uint v17541, uint v17542, uint v17543,
    uint v17544, uint v17545, uint v17546, uint v17547, uint v17548, uint v17549, uint v17550,
    uint v17551, uint v17552, uint v17553, uint v17554, uint v17555, uint v17556, uint v17557,
    float v17674, float v17715, float v17716, uint v17718, bool v17721, float v17728, float v17731,
    uint4 v17732, uint v17735, float2 v17737, float4 v17740, float4 v17743, bool v17746, float v17754,
    float v17767, float v17778, float v17785, float v17786, uint v17825, uint v17826, float v17828,
    float v17831, bool v17832, bool v17833)
{
    ApplySecondVolumesResult result;
    bool v17844 = and(v17832, v17721);
    float v17845 = v17716 - v179.y;
    float v17847 = select(v17844, v17845, asfloat(v17826));
    float v17848 = v17715 - v179.x;
    float v17850 = select(v17844, v17848, asfloat(v17825));
    float v17851 = asfloat(v17718);
    float v17852 = v17851 - v179.z;
    float v17853 = select(v17844, v17852, v17715);
    float v17854 = v17740.y + v17743.z;
    float v17855 = v17847 - v17737.y;
    float v17856 = v17848 - v17737.x;
    float v17858 = v17743.z + v17852;
    float v17866 = mad(v17858, v17858, mad(v17856, v17856, (v17855 * v17855)));
    float v17867 = mad(v17858, v798, mad(v17856, v424, (v17855 * v426)));
    float v17868 = v17867 * 2.0f;
    float v17873 = mad(v17868, v17868, (-(v17731 * mad((-v17854), v17854, v17866))));
    float v17874 = select(v17844, v17873, select(v17721, 0.0f, v17767));
    bool v17877 = and(v17832, select(v17746, false, v17721));
    bool v17878 = select((0.0f > v17874), false, v17877);
    float v17879 = sqrt(v17874);
    float v17881 = select(v17844, -1.0f, select(v17721, 1.0f, v17778));
    float v17882 = select(v17878, v17785, v17874);
    float v17884 = (-v17868) - v17879;
    float v17885 = v17879 - v17868;
    precise float v17886 = v17884 * v17785;
    bool v17888 = v17882 == 0.0f;
    float v17890 = select(or((v17884 == 0.0f), v17888), 0.0f, v17886);
    float v17891 = select(v17878, v17890, v17881);
    precise float v17892 = v17885 * v17785;
    float v17895 = select(or((v17885 == 0.0f), v17888), 0.0f, v17892);
    float v17896 = select(v17878, v17895, select(v17844, -1.0f, v17716));
    float4 v17897 = constants2[2u];
    float v17903 = mad(0.001f, v17845, (-v17897.z));
    float v17908 = mad(0.001f, v17848, (-v17897.y));
    float v17910 = select(v17844, v17908, asfloat(v17534));
    float v17913 = v17897.x + mad(0.001f, v17852, (-v17897.w));
    float v17914 = select(v17844, v17913, asfloat(v17535));
    float v17917 = mad(v17913, v798, mad(v17908, v424, (v17903 * v426)));
    float v17918 = v17917 * 2.0f;
    float v17919 = select(v17844, v17918, select(v17721, 0.0f, v17754));
    float v17920 = mad(v17913, v17913, mad(v17908, v17908, (v17903 * v17903)));
    float v17922 = mad((-v17897.x), v17897.x, v17920);
    float v17923 = select(v17844, v17922, v17851);
    float v17927 = select(v17844, mad(v17918, v17918, (-(v17731 * v17922))), v17731);
    bool v17929 = select((0.0f > v17927), false, v17877);
    float v17930 = sqrt(v17927);
    float v17931 = select(v17844, -1.0f, select(v17721, 1.0f, v17786));
    float v17933 = select(v17929, v17785, v17927);
    float v17935 = (-v17919) - v17930;
    float v17936 = v17930 - v17919;
    precise float v17937 = v17935 * v17785;
    float v17940 = select(v17929, select((v17935 == 0.0f), 0.0f, v17937), select(v17844, -1.0f, v17882));
    precise float v17941 = v17936 * v17785;
    float v17944 = select(v17929, select((v17936 == 0.0f), 0.0f, v17941), v17931);
    float v17946 = select(v17844, (1000.0f * v17940), v17940);
    float v17948 = select(v17844, (1000.0f * v17944), v17944);
    bool v17951 = and((0.0f < v17948), (0.0f < v17946));
    bool v17952 = select(v17951, v17833, true);

    float v17967;
    uint v17968;
    if (v17952)
    {
        uint v17965 = asuint(v17946);
        v17967 = v17948;
        v17968 = v17965;
    }
    else
    {
        float v17957 = asfloat(params4.Load((56u + ((v17732.y >> 6u) & 12u))));
        bool v17959 = v17957 < v17831;
        float v17962 = select(v17959, min(min(v17831, v17946), v17948), v17948);
        uint v17963 = select(v17959, 0u, 1u);
        v17967 = v17962;
        v17968 = v17963;
    }
    uint v17970 = select(select(v17951, false, v17844), 1u, v17968);
    float v17978 = select(or((0.0f < v17891), (0.0f < v17896)), min(v17831, max(v17891, v17896)), 0.0f);
    float v17979 = select(and((0u != v17970), v17844), v17978, v17967);
    float v17980 = rsqrt(v17728);
    float4 v17981 = constants0[73u];
    float4 v17985 = constants0[128u];
    float4 v17987 = constants2[11u];
    float4 v17991 = constants2[12u];
    float4 v17993 = constants2[14u];
    float v17997 = min(v17985.z, v17979);
    float v17998 = select(v17844, v17997, v17891);
    float v17999 = v17997 - v17828;
    float v18004 = v17999 * rcp(max(1.0f, round((0.005f * v17999))));
    float v18007 = min(max(1e-06f, v18004), max(0.01f, v17999));
    float v18008 = select(v17844, v18007, v17967);
    float v18010 = min(mad(0.5f, v18007, v17828), v17997);
    float v18011 = mad(v18010, v426, v17847);
    float v18012 = select(v17844, v18011, v17914);
    float v18013 = mad(v18010, v424, v17850);
    float v18015 = select(v17844, v18013, asfloat(v17547));
    float v18016 = mad(v18010, v798, v17853);
    float v18018 = select(v17844, v18016, asfloat(v17970));
    float v18019 = v18011 - v17737.y;
    float v18020 = v18013 - v17737.x;
    float v18021 = v17743.z + v18016;
    precise float v18023 = v17980 * v426;
    precise float v18027 = v17980 * v424;
    float v18031 = saturate((v17993.x * v17828));
    float v18032 = select(v17844, v18031, v17919);
    float v18033 = mad(v18021, v18021, mad(v18020, v18020, (v18019 * v18019)));
    precise float v18034 = v17980 * v798;
    float v18037 = mad(v17981.x, select((v424 == 0.0f), 0.0f, v18027), (v17981.y * select(v905, 0.0f, v18023)));
    float v18039 = sqrt(v18033);
    float v18040 = mad(v17981.z, select((v798 == 0.0f), 0.0f, v18034), v18037);
    float v18041 = v17987.w * (v17987.z - v18031);
    float v18045 = select(v17844, min(max(v18040, -1.0f), 1.0f), v17896);
    float v18046 = v18039 - v17743.z;
    float v18048 = select(v17844, v18046, asfloat(v17548));
    bool v18049 = v17987.z > v18032;
    float v18052 = v17987.z * v18031;
    precise float v18054 = v18052 * rcp((v18041 + v18031));
    float v18056 = select((v18052 == 0.0f), 0.0f, v18054);
    float v18057 = select(and(v18049, v17844), v18056, select(v17844, v18041, v17933));
    bool v18058 = select(v18049, false, v17844);
    float v18062 = 1.0f - v17987.z;
    float v18063 = select(v18058, v18062, v17923);
    float v18065 = (-1.0f + v18032) * v18062;
    float v18066 = select(v18058, v18065, v17919);
    float v18067 = mad(v18065, rcp(((1.000001f - v18032) - v18057)), 1.0f);
    float v18068 = select(v18058, v18067, v18057);
    precise float v18072 = log2(saturate((0.00025f * v18046))) * 0.5f;
    float v18077 = select(v17844, exp2(v18072), v18066);
    uint v18078 = v17732.y & 12u;
    float v18080 = asfloat(params1.Load((1756u + v18078)));
    float4 v18083 = image16.SampleLevel(filter2, float2(v18077, select(v17844, 0.375f, v18063)), 0.0f);
    float4 v18092 = image16.SampleLevel(filter2, float2(v18077, select(v17844, 0.125f, v17910)), 0.0f);
    uint v18096 = asuint(v18092.y);
    float4 v18102 = image16.SampleLevel(filter2, float2(v18077, select(v17844, 0.625f, v18063)), 0.0f);
    float v18112 = v17987.y + -1.0f;
    float v18113 = select(v17844, v18112, v18066);
    float4 v18115 = constants0[72u];
    float v18118 = v17991.y - v17991.x;
    float v18119 = select(v17844, v18118, v17910);
    float v18120 = mad(v18118, saturate(mad(v18039, v17993.y, v17993.z)), v17991.x);
    float v18121 = v18120 * mad(v18112, saturate(v18068), 1.0f);
    float v18123 = asfloat(select(v17844, asuint(v18083.z), v17540));
    float v18125 = select(v17844, (v18123 * v18121), v17536);
    float v18128 = select(v17844, (v18083.y * v18121), asfloat(v17537));
    float v18129 = asfloat(select(v17844, asuint(v18083.x), v17538));
    float v18131 = select(v17844, (v18129 * v18121), v18129);
    float v18132 = asfloat(select(v17844, asuint(v18092.z), v17554));
    float v18134 = select(v17844, (v18132 * v18121), v18123);
    float v18137 = select(v17844, (v18092.y * v18121), asfloat(v17541));
    float v18138 = asfloat(select(v17844, asuint(v18102.z), v17557));
    float v18140 = select(v17844, (v18138 * v18121), v18068);
    float v18142 = max(max(v18131, v18128), v18125);
    float v18144 = select(v17844, v18142, asfloat(v17551));
    float v18145 = asfloat(select(v17844, asuint(v18102.y), v17556));
    float v18147 = select(v17844, (v18145 * v18121), v18063);
    float v18148 = asfloat(select(v17844, asuint(v18102.x), v17555));
    float v18150 = select(v17844, (v18148 * v18121), v17728);
    float v18151 = asfloat(select(v17844, asuint(v18092.x), v17552));
    float v18153 = select(v17844, (v18151 * v18121), asfloat(v17542));
    float v18156 = select(v17844, (v18115.x * v18142), asfloat(v17546));
    bool v18158 = select((v18080 > v18018), v17833, true);

    float v18220, v18221, v18222;
    uint v18223, v18224, v18225, v18226, v18227, v18228;
    if (v18158)
    {
        uint v18214 = select(v17844, 0u, v17549);
        uint v18215 = select(v17844, 0u, v17543);
        uint v18216 = select(v17844, 0u, v17544);
        uint v18217 = select(v17844, 0u, v17545);
        uint v18218 = select(v17844, 0x3f800000u, v17539);
        v18220 = v18150;
        v18221 = v18140;
        v18222 = v18147;
        v18223 = v18218;
        v18224 = v18215;
        v18225 = v18216;
        v18226 = v18217;
        v18227 = v18214;
        v18228 = v17550;
    }
    else
    {
        float4 v18160 = constants0[33u];
        float4 v18163 = constants0[34u];
        float v18169 = mad((-v18160.y), v18012, (1.0f - v18163.y));
        float4 v18170 = image22.SampleLevel(filter0, float2(mad(v18160.x, v18015, v18163.x), v18169), 0.0f);
        float4 v18174 = constants0[167u];
        float4 v18176 = constants0[179u];
        float v18180 = v18170.x - v18018;
        precise float v18181 = v18180 * rcp((1e-07f + v18174.w));
        float v18184 = saturate(select((v18180 == 0.0f), 0.0f, v18181));
        float v18186 = v18184 * v18170.z;
        uint v18187 = asuint(v18186);
        uint v18189 = select((v18018 < (v18170.y - v18176.x)), 0u, 0x3f800000u);
        if (!(0.0f < v18186))
        {
            v18220 = v18150;
            v18221 = v18140;
            v18222 = v18147;
            v18223 = v18189;
            v18224 = 0u;
            v18225 = 0u;
            v18226 = 0u;
            v18227 = 0u;
            v18228 = v18187;
        }
        else
        {
            float4 v18192 = constants0[51u];
            float4 v18196 = constants0[57u];
            float v18200 = v18192.z * v18186;
            uint v18201 = asuint(v18200);
            float v18202 = v18192.y * v18186;
            uint v18203 = asuint(v18202);
            float v18204 = v18192.x * v18186;
            uint v18205 = asuint(v18204);
            float v18206 = mad(v18196.z, v18186, v18140);
            float v18207 = mad(v18196.y, v18186, v18147);
            float v18208 = mad(v18196.x, v18186, v18150);
            uint v18211 = asuint(max(max(v18204, v18202), v18200));
            v18220 = v18208;
            v18221 = v18206;
            v18222 = v18207;
            v18223 = v18189;
            v18224 = v18205;
            v18225 = v18203;
            v18226 = v18201;
            v18227 = v18211;
            v18228 = v18187;
        }
    }
    float v18229 = rcp(v17740.x);
    float v18230 = asfloat(v18228);
    float v18231 = -v18048;
    precise float v18232 = v18231 * v18229;
    float v18235 = select((v18231 == 0.0f), 0.0f, v18232) + 1.0f;
    float v18236 = saturate(v18235);
    float4 v18237 = constants0[50u];
    float4 v18241 = constants0[132u];
    float4 v18244 = constants0[63u];
    float4 v18246 = constants0[66u];
    float4 v18250 = constants0[67u];
    float4 v18254 = constants0[56u];
    float v18261 = mad(mad(v18241.z, v18236, v18015), v18244.x, 0.5f);
    float v18263 = mad(mad(v18241.w, v18236, v18012), v18244.x, 0.5f);
    float v18264 = select(v17844, v18263, v18230);
    float v18267 = saturate(mad((-(v18048 - v18250.x)), v18250.y, 1.0f));
    float4 v18268 = image24.SampleLevel(filter6, float2(select(v17844, v18261, v18151), v18264), 0.0f);
    float v18273 = saturate(mad((-(v18048 - v18246.x)), v18246.y, 1.0f));
    float v18279 = mad(v18250.z, ((v18267 * v18267) * v18267), (v18246.z * ((v18273 * v18273) * v18273)));
    float v18281 = v18237.y * v18279;
    float v18282 = select(v17844, v18281, v18132);
    float v18283 = v18237.z * v18279;
    float v18284 = select(v17844, v18283, v18148);
    float v18285 = asfloat(v18224);
    float v18287 = select(v17844, mad(v18237.x, v18279, v18285), v18285);
    float v18288 = asfloat(v18225);
    float v18290 = select(v17844, mad(v18237.y, v18279, v18288), v18288);
    float v18291 = asfloat(v18226);
    float v18293 = select(v17844, mad(v18237.z, v18279, v18291), v18291);
    float v18295 = select(v17844, mad(v18254.x, v18279, v18220), v18220);
    float v18297 = max(max((v18237.x * v18279), v18281), v18283);
    float v18299 = select(v17844, mad(v18254.y, v18279, v18222), v18222);
    float v18301 = select(v17844, mad(v18254.z, v18279, v18221), v18221);
    float v18304 = select(v17844, (v18297 + asfloat(v18227)), v18151);
    float v18305 = select(v17844, v18268.x, v18230);
    bool v18308 = select((abs(v18305) > 0.0f), v17833, true);

    float v18329;
    uint v18330, v18331;
    if (v18308)
    {
        uint v18327 = select(v17844, 0u, select(v17844, v18096, v17553));
        v18329 = v18048;
        v18330 = v18227;
        v18331 = v18327;
    }
    else
    {
        float4 v18313 = constants0[131u];
        float4 v18315 = constants0[169u];
        float v18317 = -0.05f + v18313.w;
        uint v18318 = asuint(v18317);
        float v18319 = saturate(((v18048 - v17740.x) * v17740.z)) - v18317;
        float v18322 = saturate(mad(-20.0f, v18319, 1.0f)) * v18305;
        uint v18324 = asuint((v18315.w * v18322));
        v18329 = v18322;
        v18330 = v18318;
        v18331 = v18324;
    }
    float v18335 = v179.y + v18012;
    float v18336 = select(v17844, v18335, v18329);
    float v18337 = v179.x + v18015;
    float v18338 = select(v17844, v18337, v18015);
    float v18339 = v179.z + v18018;
    float v18341 = select(v17844, v18339, asfloat(v18330));
    uint v18342 = select(v17844, 0u, select(v17844, asuint(v18268.x), v18228));
    uint v18344 = select(useRecordBias, (recordDescriptor << 4u), 0u);
    float2 v18346 = asfloat(lightRecords.Load2((v18344 + 23072u)));
    float4 v18349 = constants0[52u];
    float4 v18353 = constants0[58u];
    float v18358 = select(v17844, (v18346.y * 0.5f), v18012);
    float v18359 = asfloat(v18331);
    float v18364 = select(v17844, mad(v18349.x, v18359, v18287), v18287);
    uint v18365 = asuint(v18364);
    float v18366 = rcp(v18358);
    float v18368 = select(v17844, mad(v18349.y, v18359, v18290), v18290);
    uint v18369 = asuint(v18368);
    float v18371 = select(v17844, mad(v18349.z, v18359, v18293), v18293);
    uint v18372 = asuint(v18371);
    float v18373 = max((v18349.x * v18359), (v18349.y * v18359));
    float v18375 = select(v17844, max(v18373, (v18349.z * v18359)), v18138);
    uint v18376 = asuint(v18375);
    float v18378 = select(v17844, mad(v18353.x, v18359, v18295), v18295);
    float v18380 = select(v17844, mad(v18353.y, v18359, v18299), v18299);
    float v18382 = select(v17844, mad(v18353.z, v18359, v18301), v18301);
    float v18383 = v18304 + v18375;
    precise float v18384 = v18337 * v18366;
    precise float v18387 = v18335 * v18366;
    precise float v18390 = v18339 * v18366;
    float v18393 = v18383 + v18144;
    float v18394 = select(v17844, v18393, v18144);
    uint v18395 = asuint(v18394);
    float v18397 = select(v17844, mad(v18115.y, v18383, v18156), v18156);
    uint v18398 = asuint(v18397);
    float v18399 = mad(select((v18337 == 0.0f), 0.0f, v18384), 0.5f, 0.5f);
    float v18401 = select(v17844, saturate(v18399), v18282);
    uint v18402 = asuint(v18401);
    float v18403 = mad(select((v18335 == 0.0f), 0.0f, v18387), 0.5f, 0.5f);
    float v18405 = select(v17844, saturate(v18403), v18284);
    float v18406 = mad(select((v18339 == 0.0f), 0.0f, v18390), 0.5f, 0.5f);
    float v18408 = select(v17844, saturate(v18406), v18145);
    uint v18409 = asuint(v18408);
    float v18410 = select(v17844, v18393, v18304);
    bool v18411 = 0.0f < v18401;
    bool v18412 = 0.0f < v18405;
    bool v18413 = 0.0f < v18408;
    bool v18416 = select(and(v18413, and(v18412, v18411)), v17833, true);
    bool v18428 = 1.0f > v18408;
    bool v18427 = 1.0f > v18405;
    bool v18426 = 1.0f > v18401;
    bool v18434 = and(v18427, v18426);
    bool v18435 = and(v18428, v18434);
    bool v18436 = select(v18435, v18416, true);
    bool v18437 = !v18436;
    uint bounds18423 = votePair(wave, 88u, (!v18416), v18437);

    float v19094, v19095, v19096, v19097, v19098, v19099;
    uint v19100, v19101, v19102, v19103, v19104, v19105;
    float v19106;
    uint v19107, v19108, v19109, v19110;
    if ((bounds18423 & 1u) == 0u)
    {
        v19094 = v18378;
        v19095 = v18382;
        v19096 = v18380;
        v19097 = v18125;
        v19098 = v18128;
        v19099 = v18131;
        v19100 = v18365;
        v19101 = v18369;
        v19102 = v18372;
        v19103 = v18398;
        v19104 = v18342;
        v19105 = v18395;
        v19106 = v18410;
        v19107 = v18331;
        v19108 = v18402;
        v19109 = v18409;
        v19110 = v18376;
    }
    else
    {
        bool v18431 = and(v18413, and(v18412, and(v18411, v17844)));
        uint v18432 = select(v18431, 0u, v18342);
        float v18433 = select(v18431, v18394, v18410);
        if ((bounds18423 & 2u) == 0u)
        {
            v19094 = v18378;
            v19095 = v18382;
            v19096 = v18380;
            v19097 = v18125;
            v19098 = v18128;
            v19099 = v18131;
            v19100 = v18365;
            v19101 = v18369;
            v19102 = v18372;
            v19103 = v18398;
            v19104 = v18432;
            v19105 = v18395;
            v19106 = v18433;
            v19107 = v18331;
            v19108 = v18402;
            v19109 = v18409;
            v19110 = v18376;
        }
        else
        {
            // Test the two mask slices for this cell in increasing bit order.
            bool inVolume18448 = and(v18428, and(v18427, and(v18426, v18431)));
            float v18452 = v18346.x + -1.0f;
            float v18459 = min(v18452, float(uint((v18346.x * v18401))));
            float v18460 = min(v18452, float(uint((v18346.x * v18405))));
            float v18461 = min(v18452, float(uint((v18346.x * v18408))));
            uint v18464 = select(inVolume18448, uint(v18459), v18331);
            uint v18466 = select(inVolume18448, uint(v18460), v18402);
            uint v18467 = uint((v18461 * 2.0f));
            uint v18468 = select(inVolume18448, 0u, v18432);
            float v18469 = select(inVolume18448, v18394, v18433);
            uint v18471 = 0u;
            float v18472 = v18378;
            float v18473 = v18382;
            float v18474 = v18380;
            float v18475 = v18125;
            float v18476 = v18128;
            float v18477 = v18131;
            uint v18478 = v18365;
            uint v18479 = v18369;
            uint v18480 = v18372;
            uint v18481 = v18398;
            uint v18482 = v18468;
            uint v18483 = v18395;
            float v18484 = v18469;
            uint v18485 = v18409;
            uint v18486 = v18376;

            float v19073, v19074, v19075, v19076, v19077, v19078;
            uint v19079, v19080, v19081, v19082, v19083, v19084;
            float v19085;
            uint v19086, v19087;
            [loop] while (true)
            {
                uint v18488 = select(inVolume18448, (v18471 + v18467), v18485);
                uint4 v18489 = lightMasks.Load(int4(v18464, v18466, v18488, 0u));
                uint union18749 = combinedMask(wave, 96u, v18471, select(inVolume18448, v18489.x, 0u));
                if (union18749 == 0u)
                {
                    uint v19071 = select(inVolume18448, v18489.x, v18485);
                    v19073 = v18472;
                    v19074 = v18473;
                    v19075 = v18474;
                    v19076 = v18475;
                    v19077 = v18476;
                    v19078 = v18477;
                    v19079 = v18478;
                    v19080 = v18479;
                    v19081 = v18480;
                    v19082 = v18481;
                    v19083 = v18482;
                    v19084 = v18483;
                    v19085 = v18484;
                    v19086 = v19071;
                    v19087 = v18486;
                }
                else
                {
                    uint v18752 = select(inVolume18448, union18749, v18486);
                    uint v18753 = v18471 << 5u;
                    uint v18755 = 0u;
                    float v18756 = v18472;
                    float v18757 = v18473;
                    float v18758 = v18474;
                    float v18759 = v18475;
                    float v18760 = v18476;
                    float v18761 = v18477;
                    uint v18762 = v18478;
                    uint v18763 = v18479;
                    uint v18764 = v18480;
                    uint v18765 = v18481;
                    uint v18766 = v18482;
                    uint v18767 = v18483;
                    float v18768 = v18484;
                    uint v18769 = v18752;
                    uint remaining18754 = union18749;

                    float v19021, v19022, v19023;
                    uint v19024, v19025, v19026, v19027;
                    float v19040;
                    uint v19044;
                    float v19046, v19049, v19052;
                    uint v19056, v19061;
                    [loop] while (true)
                    {
                        uint v18798 = uint(firstbitlow(remaining18754));
                        uint v18799 = v18798 + v18753;
                        uint v18801 = v18799 * 9u;
                        uint v18803 = select(inVolume18448, ((v18799 << 1u) | 1u), v18769);
                        float4 v18805 = lightTable[min(v18803, 0x07ffffffu)];
                        float v18806 = v18805.x;
                        float v18807 = v18805.y;
                        float v18808 = v18805.z;
                        uint v18827;
                        float3 localPosition = toVolumeSpace(lightRecords, v18344, v18801,
                            float3(v18338, v18336, v18341), v18827);
                        float v18922 = localPosition.y;
                        float v18928 = localPosition.z;
                        float v18933 = localPosition.x;
                        float v18952, v18953, v18954;

                        if (((v18827 >> 2u) & 1u) != 1u)
                        {
                            float v18947 = mad(v18933, v18933, mad(v18928, v18928, (v18922 * v18922)));
                            float v18950 = select((1.0f > sqrt(v18947)), 1.0f, 0.0f);
                            v18952 = v18950;
                            v18953 = v18950;
                            v18954 = v18950;
                        }
                        else
                        {
                            float v18937 = select((abs(v18933) < 1.0f), 1.0f, 0.0f);
                            float v18940 = select((abs(v18922) < 1.0f), 1.0f, 0.0f);
                            float v18943 = select((abs(v18928) < 1.0f), 1.0f, 0.0f);
                            v18952 = v18943;
                            v18953 = v18940;
                            v18954 = v18937;
                        }
                        uint v18956 = select(inVolume18448, asuint(v18806), v18769);
                        float v18961 = ((0.003921569f * v18954) * v18953) * v18952;
                        uint v18964 = min(((((v18801 + 1447u) << 4u) + v18344) | 12u), 0x7fffffc0u);
                        uint v18972 = (v18827 >> 8u) & 31u;
                        float v18974 = v18961 * float((lightRecords.Load(v18964) & 255u));
                        float v18976 = v18974 * v18808;
                        float v18977 = v18974 * v18807;
                        float v18978 = asfloat(v18956);
                        float v18979 = v18974 * v18978;
                        float v18980 = select(inVolume18448, v18979, v18978);

                        float v19028, v19029, v19030, v19031, v19032;
                        if ((v18827 & 3u) == 0u)
                        {
                            uint v19019 = asuint(v18980);
                            v19021 = v18759;
                            v19022 = v18760;
                            v19023 = v18761;
                            v19024 = v18762;
                            v19025 = v18763;
                            v19026 = v18764;
                            v19027 = v19019;
                            v19028 = v18977;
                            v19029 = v18976;
                            v19030 = 0.0f;
                            v19031 = 0.0f;
                            v19032 = 0.0f;
                        }
                        else
                        {
                            float v18982 = 1.0f - v18974;
                            precise float v18986 = 0.0f - v18768;
                            precise float v18988 = 0.0f - asfloat(v18765);
                            float v18990 = select(inVolume18448, (v18982 * v18761), v18761);
                            float v18992 = select(inVolume18448, (v18982 * v18760), v18760);
                            float v18994 = select(inVolume18448, (v18982 * v18759), v18759);
                            precise float v18996 = 0.0f - asfloat(v18767);
                            float v18997 = -v18974;
                            float v18998 = asfloat(v18762);
                            float v19000 = select(inVolume18448, mad(v18997, v18998, v18998), v18998);
                            uint v19001 = asuint(v19000);
                            float v19002 = asfloat(v18763);
                            float v19004 = select(inVolume18448, mad(v18997, v19002, v19002), v19002);
                            uint v19005 = asuint(v19004);
                            float v19006 = asfloat(v18764);
                            float v19008 = select(inVolume18448, mad(v18997, v19006, v19006), v19006);
                            uint v19009 = asuint(v19008);
                            float v19011 = select(inVolume18448, ((v18979 - v18756) * v18974), v18978);
                            uint v19012 = asuint(v19011);
                            float v19013 = (v18977 - v18758) * v18974;
                            float v19014 = (v18976 - v18757) * v18974;
                            float v19015 = v18986 * v18974;
                            float v19016 = v18988 * v18974;
                            float v19017 = v18996 * v18974;
                            v19021 = v18994;
                            v19022 = v18992;
                            v19023 = v18990;
                            v19024 = v19001;
                            v19025 = v19005;
                            v19026 = v19009;
                            v19027 = v19012;
                            v19028 = v19013;
                            v19029 = v19014;
                            v19030 = v19016;
                            v19031 = v19015;
                            v19032 = v19017;
                        }
                        uint v19034 = 1u << (v18798 & 31u);
                        float v19036 = asfloat(v18766);
                        v19040 = select(inVolume18448, (v18768 + v19031), v18768);
                        float v19041 = asfloat(v18765);
                        float v19043 = select(inVolume18448, (v19041 + v19030), v19041);
                        v19044 = asuint(v19043);
                        v19046 = select(inVolume18448, (v18757 + v19029), v18757);
                        v19049 = select(inVolume18448, (v18758 + v19028), v18758);
                        v19052 = select(inVolume18448, (v18756 + asfloat(v19027)), v18756);
                        float v19053 = asfloat(v18767);
                        float v19055 = select(inVolume18448, (v19032 + v19053), v19053);
                        v19056 = asuint(v19055);
                        float v19058 = mad((0.032258064f * (-1.0f + v19036)), float(v18972), (1.0f - v19036));
                        float v19060 = select(inVolume18448, mad(v19058, v18974, v19036), v19036);
                        v19061 = asuint(v19060);
                        uint v19062 = v18755 + 1u;
                        bool v19064 = or((remaining18754 == v19034), (v19062 >= 4096u));
                        if (v19064) break;
                        uint v19066 = v19034 ^ remaining18754;
                        uint v19067 = select(inVolume18448, v19066, v19027);
                        v18755 = v19062;
                        v18756 = v19052;
                        v18757 = v19046;
                        v18758 = v19049;
                        v18759 = v19021;
                        v18760 = v19022;
                        v18761 = v19023;
                        v18762 = v19024;
                        v18763 = v19025;
                        v18764 = v19026;
                        v18765 = v19044;
                        v18766 = v19061;
                        v18767 = v19056;
                        v18768 = v19040;
                        v18769 = v19067;
                        remaining18754 = v19066;
                    }
                    uint v19069 = select(inVolume18448, 0u, v18485);
                    v19073 = v19052;
                    v19074 = v19046;
                    v19075 = v19049;
                    v19076 = v19021;
                    v19077 = v19022;
                    v19078 = v19023;
                    v19079 = v19024;
                    v19080 = v19025;
                    v19081 = v19026;
                    v19082 = v19044;
                    v19083 = v19061;
                    v19084 = v19056;
                    v19085 = v19040;
                    v19086 = v19069;
                    v19087 = v19027;
                }
                uint v19088 = v18471 + 1u;
                if (v19088 == 2u) break;
                v18471 = v19088;
                v18472 = v19073;
                v18473 = v19074;
                v18474 = v19075;
                v18475 = v19076;
                v18476 = v19077;
                v18477 = v19078;
                v18478 = v19079;
                v18479 = v19080;
                v18480 = v19081;
                v18481 = v19082;
                v18482 = v19083;
                v18483 = v19084;
                v18484 = v19085;
                v18485 = v19086;
                v18486 = v19087;
            }
            v19094 = v19073;
            v19095 = v19074;
            v19096 = v19075;
            v19097 = v19076;
            v19098 = v19077;
            v19099 = v19078;
            v19100 = v19079;
            v19101 = v19080;
            v19102 = v19081;
            v19103 = v19082;
            v19104 = v19083;
            v19105 = v19084;
            v19106 = v19085;
            v19107 = v18464;
            v19108 = v18466;
            v19109 = v19086;
            v19110 = v19087;
        }
    }
    float v19111 = asfloat(v19105);
    bool v19112 = 0.0f < v19111;
    float v19113 = rcp(v19111);
    float v19114 = asfloat(v19103);
    precise float v19115 = v19113 * v19114;
    float v19119 = select(v17844, select((v19114 == 0.0f), 0.0f, v19115), asfloat(v19107));
    uint v19120 = asuint(v19119);
    precise float v19121 = v19113 * v19106;
    float v19124 = select(v17844, select((v19106 == 0.0f), 0.0f, v19121), v19106);
    uint v19125 = asuint(v19124);
    uint v19127 = select(v17844, select(v19112, v19120, v19103), v19105);
    uint v19129 = select(v17844, select(v19112, v19125, 0x3f800000u), v19103);
    bool v19132 = select((0.0f == asfloat(v19104)), v17833, true);

    float v19382, v19383, v19384, v19385, v19386, v19387;
    uint v19388, v19389, v19390, v19391, v19392, v19393;
    uint v19394, v19395, v19396, v19397;
    if (v19132)
    {
        uint v19374 = asuint(v18153);
        uint v19375 = asuint(v18336);
        uint v19376 = asuint(v18338);
        uint v19377 = asuint(v18341);
        uint v19378 = select(v17844, 0u, v19125);
        uint v19379 = select(v17844, 0u, v19120);
        uint v19380 = select(v17844, 0u, v19108);
        v19382 = v18018;
        v19383 = v19097;
        v19384 = v19098;
        v19385 = v19099;
        v19386 = v18134;
        v19387 = v18137;
        v19388 = v19374;
        v19389 = v19129;
        v19390 = v19376;
        v19391 = v19375;
        v19392 = v19377;
        v19393 = v19104;
        v19394 = v19127;
        v19395 = v19378;
        v19396 = v19379;
        v19397 = v19380;
    }
    else
    {
        float4 v19134 = constants1[33u];
        float4 v19139 = constants1[34u];
        float4 v19144 = constants1[35u];
        float v19155 = mad(v19134.z, v18341, mad(v19134.y, v18336, (v19134.x * v18338)));
        float v19156 = mad(v19139.z, v18341, mad(v19139.y, v18336, (v19139.x * v18338)));
        float v19157 = mad(v19144.z, v18341, mad(v19144.y, v18336, (v19144.x * v18338)));
        float v19158 = v19134.w + v19155;
        float v19159 = v19139.w + v19156;
        float v19160 = v19144.w + v19157;
        float v19161 = mad(v19158, 2.0f, -1.0f);
        float v19162 = mad(v19159, 2.0f, -1.0f);
        bool v19167 = or((abs(v19162) > 1.0f), (abs(v19161) > 1.0f));
        float v19168 = select(v19167, 0.0f, v19162);
        float v19169 = select(v19167, 1.0f, v19158);

        float v19191, v19192;
        uint v19193, v19194;
        if (v19167)
        {
            uint v19188 = select(v19167, 0u, v19109);
            uint v19189 = select(v19167, 0u, v19110);
            v19191 = v19169;
            v19192 = v19168;
            v19193 = v19188;
            v19194 = v19189;
        }
        else
        {
            float4 v19175 = image20.SampleLevel(filter2, float2(v19158, v19159), 1.0f);
            float v19176 = v19175.x;
            uint v19178 = asuint(v19175.y);
            uint v19180 = asuint(v19175.z);
            float v19183 = max(asfloat((0x7fffffffu & asuint(v19161))), asfloat((0x7fffffffu & asuint(v19162))));
            float v19186 = saturate((10.0f * (-0.9f + v19183)));
            v19191 = v19186;
            v19192 = v19176;
            v19193 = v19178;
            v19194 = v19180;
        }
        float v19198 = max(0.0f, mad(asfloat(v19193), v19160, (-v19192)));
        float4 v19202 = constants0[68u];
        float v19205 = exp2((-1.442695f * min(asfloat(v19194), v19198)));
        float4 v19206 = constants0[69u];
        precise float v19210 = v19205 + v19202.y;
        float v19211 = saturate(v19210);
        float v19213 = mad((v19202.z - v19211), v19191, v19211);
        precise float v19216 = 0.25f * log2((0.000125f * v18018));
        float4 v19218 = ramp21.SampleLevel(filter2, exp2(v19216), 0.0f);
        float v19225 = asfloat(params2.Load((240u + ((v17732.y >> 2u) & 12u))));
        float3 v19228 = asfloat(probeData.Load3((1996u + v17735)));
        float v19232 = mad(v19228.z, v18338, v19228.x);
        float v19233 = mad(v19228.z, v18336, v19228.y);
        float4 v19234 = layers13.SampleLevel(filter2, float3(v19232, v19233, 0.0f), 0.0f);
        float4 v19247 = layers23.SampleLevel(filter2, float3(v19232, v19233, 0.0f), 0.0f);
        float4 v19251 = constants0[134u];
        float4 v19255 = constants0[148u];
        float4 v19257 = constants0[162u];
        float v19260 = saturate((v19251.w * v18018));
        float4 v19261 = constants0[161u];
        float v19263 = v19257.w * v19099;
        float v19271 = exposure * (0.88622755f * (v19247.x - v19234.x));
        float v19272 = exposure * (0.88622755f * (v19247.y - v19234.y));
        float v19273 = exposure * (0.88622755f * (v19247.z - v19234.z));
        float v19274 = mad(v19271, v19260, (exposure * (0.88622755f * v19234.x)));
        float v19275 = mad(v19272, v19260, (exposure * (0.88622755f * v19234.y)));
        float v19276 = mad(v19273, v19260, (exposure * (0.88622755f * v19234.z)));
        float v19277 = asfloat(v18223);
        float v19278 = v19261.z * v19277;
        float v19280 = asfloat(v19129);
        float v19284 = (v19274 * v19280) * v19278;
        float v19285 = (v19275 * v19280) * v19278;
        uint v19286 = asuint(v19285);
        float v19287 = (v19276 * v19280) * v19278;
        uint v19288 = asuint(v19287);
        float v19289 = asfloat(v19100);
        float v19290 = asfloat(v19101);
        float v19291 = asfloat(v19102);
        float v19294 = mad(v19255.z, max(max(v19289, v19290), v19291), -1.0f);
        float v19297 = saturate((v19294 * select(isinf(-2.0f), 2.0f, -2.0f)));
        float v19299 = v19297 * asfloat(v19127);
        float v19302 = mad((-v19299), v19299, 1.0f);
        float v19304 = mad((-(v18045 + v18045)), v19299, mad(v19299, v19299, 1.0f));
        float v19306 = asfloat(params1.Load((1224u + v18078)));
        precise float v19309 = 1.5f * log2(v19304);
        precise float v19312 = v19302 * rcp(exp2(v19309));
        float v19315 = v19213 * v19277;
        float v19316 = 0.07957747f * select((v19302 == 0.0f), 0.0f, v19312);
        uint v19317 = asuint(v19316);
        float v19326 = mad((v19225 * ((v19206.x * v19315) * v19218.x)), v19316, v19284);
        uint v19327 = asuint(v19326);
        float v19330 = v19225 * ((v19206.z * v19315) * v19218.z);
        uint v19331 = asuint(v19330);
        float v19333 = mad((v19225 * ((v19206.y * v19315) * v19218.y)), v19316, v19285);
        float v19338 = saturate((1.3333334f * (-0.25f + v19213)));
        float v19339 = mad(v19333, v19290, ((v19257.w * v19098) * v19285));
        float v19340 = v18153 * v19338;
        float v19341 = v18137 * v19338;
        float v19342 = v18134 * v19338;
        float v19348 = max(min(v19340, 0.0f), min(max(v19340, 0.0f), v19306));
        uint v19349 = asuint(v19348);
        float v19353 = max(min(v19341, 0.0f), min(max(v19341, 0.0f), v19306));
        float v19357 = max(min(v19342, 0.0f), min(max(v19342, 0.0f), v19306));
        float v19358 = mad(mad(v19330, v19316, v19287), v19291, ((v19257.w * v19097) * v19287));
        float v19359 = v19348 * v19277;
        float v19360 = v19353 * v19277;
        float v19361 = v19357 * v19277;
        uint4 v19362 = asuint(constants1[3u]);
        uint v19365 = select((v19362.w == 0u), v19129, 0x3f800000u);
        float v19366 = asfloat(v19365);
        float v19367 = mad(v19359, v19366, mad(v19326, v19289, (v19263 * v19284)));
        uint v19368 = asuint(v19367);
        uint v19370 = asuint(mad(v19360, v19366, v19339));
        uint v19372 = asuint(mad(v19361, v19366, v19358));
        v19382 = v19359;
        v19383 = v19360;
        v19384 = v19361;
        v19385 = v19263;
        v19386 = v19357;
        v19387 = v19353;
        v19388 = v19349;
        v19389 = v19365;
        v19390 = v19286;
        v19391 = v19288;
        v19392 = v19317;
        v19393 = v19331;
        v19394 = v19327;
        v19395 = v19372;
        v19396 = v19370;
        v19397 = v19368;
    }
    float v19398 = -1.442695f * v18008;
    float v19406 = exp2((v19398 * v19094));
    float v19407 = select(v17844, v19406, v19382);
    float v19408 = exp2((v19398 * v19096));
    float v19409 = select(v17844, v19408, v19094);
    float v19410 = exp2((v19398 * v19095));
    float v19411 = select(v17844, v19410, v18008);
    float v19413 = rcp(max(1e-06f, v19096));
    float v19414 = select(v17844, v19413, v19385);
    precise float v19415 = 1.0f - v19408;
    precise float v19416 = 1.0f - v19410;
    float v19417 = rcp(max(1e-06f, v19095));
    float v19419 = select(v17844, v19417, asfloat(v18223));
    precise float v19420 = 1.0f - v19406;
    float v19422 = v19416 * asfloat(v19395);
    float v19423 = select(v17844, v19422, v19387);
    float v19425 = v19415 * asfloat(v19396);
    float v19426 = select(v17844, v19425, v19386);
    float v19428 = select(v17844, (-200.0f + (v17831 - v17828)), v19384);
    float v19432 = select(v17844, (v19422 * v19417), v17831);
    float v19433 = (v19420 * asfloat(v19397)) * rcp(max(1e-06f, v19094));
    float v19434 = select(v17844, v19433, v19096);
    float v19436 = select(v17844, (v19425 * v19413), v19095);
    float v19438 = select(v17844, (200.0f + v17828), v19383);
    bool v19439 = 0.0f < v19428;
    bool v19440 = select(v19439, v17833, true);
    uint v19447 = uint(anyInProbe(wave, 100u, (!v19440)));

    float v20859, v20860, v20861, v20862, v20863;
    uint v20864;
    float v20865, v20866;
    uint v20867;
    float v20868, v20869;
    uint v20870, v20871, v20872, v20873;
    float v20874;
    uint v20875, v20876, v20877, v20878, v20879, v20880;
    uint v20881, v20882, v20883, v20884, v20885, v20886;
    uint v20887, v20888, v20889, v20890, v20891;
    if (v19447 == 0u)
    {
        uint v20847 = asuint(v18119);
        uint v20848 = asuint(v18358);
        uint v20849 = asuint(v19409);
        uint v20850 = asuint(v19414);
        uint v20851 = asuint(v19419);
        uint v20852 = asuint(v19423);
        uint v20853 = asuint(v19426);
        uint v20854 = asuint(v19428);
        uint v20855 = asuint(v19432);
        uint v20856 = asuint(v19434);
        uint v20857 = asuint(v19436);
        v20859 = v17853;
        v20860 = v18045;
        v20861 = v17847;
        v20862 = v17850;
        v20863 = v17828;
        v20864 = v20855;
        v20865 = v17998;
        v20866 = v19411;
        v20867 = v20849;
        v20868 = v19407;
        v20869 = v18113;
        v20870 = v20857;
        v20871 = v20856;
        v20872 = v20847;
        v20873 = v20848;
        v20874 = v19438;
        v20875 = v20854;
        v20876 = v20850;
        v20877 = v20851;
        v20878 = v20853;
        v20879 = v20852;
        v20880 = v19388;
        v20881 = v19100;
        v20882 = v19101;
        v20883 = v19102;
        v20884 = v19389;
        v20885 = v19390;
        v20886 = v19391;
        v20887 = v19392;
        v20888 = v19393;
        v20889 = v19394;
        v20890 = v19395;
        v20891 = v19396;
    }
    else
    {
        bool v19450 = and(v19439, v17844);
        float v19454 = select(v19450, min(v19428, max(0.01f, (v17998 - v19438))), v17828);
        float v19457 = saturate((v17993.x * v19438));
        float v19458 = select(v19450, v19457, v19438);
        float v19459 = min(mad(0.5f, v19454, v19438), v17998);
        float v19460 = mad(v19459, v426, v17847);
        float v19461 = select(v19450, v19460, v17847);
        float v19462 = mad(v19459, v424, v17850);
        float v19463 = select(v19450, v19462, v17850);
        float v19464 = mad(v19459, v798, v17853);
        float v19465 = select(v19450, v19464, v17853);
        float v19466 = v19460 - v17737.y;
        float v19467 = v19462 - v17737.x;
        float v19468 = v17743.z + v19464;
        float v19471 = mad(v19468, v19468, mad(v19467, v19467, (v19466 * v19466)));
        float v19472 = sqrt(v19471);
        float v19474 = v17987.w * (v17987.z - v19457);
        float v19475 = v19472 - v17743.z;
        float v19477 = select(v19450, v19475, asfloat(v19390));
        bool v19478 = v17987.z > v19458;
        float v19481 = v17987.z * v19457;
        precise float v19483 = v19481 * rcp((v19474 + v19457));
        float v19486 = select(and(v19478, v19450), select((v19481 == 0.0f), 0.0f, v19483), v19458);
        bool v19487 = select(v19478, false, v19450);
        float v19492 = rcp(((1.000001f - v19486) - v19474));
        float v19493 = select(v19487, v19492, v19428);
        float v19495 = mad(((-1.0f + v19486) * v18062), v19492, 1.0f);
        float v19496 = select(v19487, v19495, v19486);
        precise float v19500 = log2(saturate((0.00025f * v19475))) * 0.5f;
        float v19505 = mad(v18119, saturate(mad(v19472, v17993.y, v17993.z)), v17991.x);
        float v19507 = select(v19450, exp2(v19500), v19426);
        float v19509 = select(v19450, 0.0f, v19496);
        float4 v19511 = image16.SampleLevel(filter2, float2(v19507, select(v19450, 0.375f, v19493)), 0.0f);
        float v19515 = asfloat(select(v19450, 0x3e000000u, v19388));
        float4 v19516 = image16.SampleLevel(filter2, float2(v19507, v19515), 0.0f);
        float4 v19525 = image16.SampleLevel(filter2, float2(v19507, select(v19450, 0.625f, v19423)), 0.0f);
        float v19533 = v19505 * mad(v18113, saturate(v19496), 1.0f);
        float v19534 = v19511.z * v19533;
        float v19535 = select(v19450, v19534, v19515);
        float v19536 = v19511.y * v19533;
        float v19538 = select(v19450, v19536, asfloat(v19100));
        float v19539 = v19511.x * v19533;
        float v19541 = select(v19450, v19539, asfloat(v19101));
        float v19542 = select(v19450, 0.0f, v19493);
        float v19543 = select(v19450, 0.0f, select(v19487, v18062, v19414));
        float v19545 = select(v19450, (v19525.z * v19533), v17998);
        float v19546 = asfloat(select(v19450, asuint(v19525.y), v19397));
        float v19548 = select(v19450, (v19546 * v19533), v18113);
        float v19550 = max(max(v19539, v19536), v19534);
        float v19552 = select(v19450, v19550, asfloat(v19391));
        float v19553 = asfloat(select(v19450, asuint(v19525.x), v19396));
        float v19555 = select(v19450, (v19553 * v19533), v18119);
        float v19556 = asfloat(select(v19450, asuint(v19516.z), v19395));
        float v19558 = select(v19450, (v19556 * v19533), v19419);
        float v19559 = asfloat(select(v19450, asuint(v19516.y), v19394));
        float v19561 = select(v19450, (v19559 * v19533), v19426);
        float v19563 = select(v19450, (v19516.x * v19533), v19423);
        float v19566 = select(v19450, (v18115.x * v19550), asfloat(v19389));
        bool v19568 = select((v18080 > v19465), v19440, true);

        float v19627, v19628, v19629, v19630, v19631, v19632;
        uint v19633, v19634, v19635;
        if (v19568)
        {
            uint v19622 = select(v19450, 0u, v19392);
            uint v19623 = select(v19450, 0x3f800000u, v19102);
            uint v19625 = select(v19450, asuint(v19516.x), v19393);
            v19627 = v19545;
            v19628 = v19548;
            v19629 = v19555;
            v19630 = v19509;
            v19631 = v19542;
            v19632 = v19543;
            v19633 = v19623;
            v19634 = v19622;
            v19635 = v19625;
        }
        else
        {
            float4 v19570 = constants0[33u];
            float4 v19573 = constants0[34u];
            float v19579 = mad((-v19570.y), v19461, (1.0f - v19573.y));
            float4 v19580 = image22.SampleLevel(filter0, float2(mad(v19570.x, v19463, v19573.x), v19579), 0.0f);
            float4 v19584 = constants0[167u];
            float4 v19586 = constants0[179u];
            float v19590 = v19580.x - v19465;
            precise float v19592 = v19590 * rcp((1e-07f + v19584.w));
            float v19595 = saturate(select((v19590 == 0.0f), 0.0f, v19592));
            float v19597 = v19595 * v19580.z;
            uint v19598 = asuint(v19597);
            uint v19599 = select((v19465 < (v19580.y - v19586.x)), 0u, 0x3f800000u);
            bool v19601 = select((0.0f < v19597), v769, true);
            if (v19601)
            {
                v19627 = v19545;
                v19628 = v19548;
                v19629 = v19555;
                v19630 = 0.0f;
                v19631 = 0.0f;
                v19632 = 0.0f;
                v19633 = v19599;
                v19634 = 0u;
                v19635 = v19598;
            }
            else
            {
                float4 v19603 = constants0[51u];
                float4 v19607 = constants0[57u];
                float v19611 = v19603.z * v19597;
                float v19612 = v19603.y * v19597;
                float v19613 = v19603.x * v19597;
                float v19614 = mad(v19607.z, v19597, v19545);
                float v19615 = mad(v19607.y, v19597, v19548);
                float v19616 = mad(v19607.x, v19597, v19555);
                uint v19619 = asuint(max(max(v19613, v19612), v19611));
                v19627 = v19614;
                v19628 = v19615;
                v19629 = v19616;
                v19630 = v19613;
                v19631 = v19612;
                v19632 = v19611;
                v19633 = v19599;
                v19634 = v19619;
                v19635 = v19598;
            }
        }
        float v19639 = saturate(mad((-(v19477 - v18246.x)), v18246.y, 1.0f));
        float v19646 = saturate(mad((-(v19477 - v18250.x)), v18250.y, 1.0f));
        float v19649 = mad(v18250.z, ((v19646 * v19646) * v19646), (v18246.z * ((v19639 * v19639) * v19639)));
        float v19650 = select(v19450, v19649, v19556);
        float v19652 = v18237.y * v19649;
        float v19653 = select(v19450, v19652, v19546);
        float v19656 = select(v19450, mad(v18237.x, v19649, v19630), v19630);
        float v19658 = select(v19450, mad(v18237.y, v19649, v19631), v19631);
        float v19660 = select(v19450, mad(v18237.z, v19649, v19632), v19632);
        float v19662 = select(v19450, mad(v18254.x, v19649, v19629), v19629);
        float v19664 = max(max((v18237.x * v19649), v19652), (v18237.z * v19649));
        float v19665 = select(v19450, v19664, v19553);
        float v19667 = select(v19450, mad(v18254.y, v19649, v19628), v19628);
        float v19669 = select(v19450, mad(v18254.z, v19649, v19627), v19627);
        float v19670 = asfloat(v19634);
        bool v19671 = WaveActiveAnyTrue(v19450);

        float v19692, v19693;
        if (v19671)
        {
            float v19674 = -v19477;
            precise float v19675 = v19674 * v18229;
            float v19678 = select((v19674 == 0.0f), 0.0f, v19675) + 1.0f;
            float v19679 = saturate(v19678);
            float v19682 = mad(mad(v18241.z, v19679, v19463), v18244.x, 0.5f);
            float v19684 = mad(mad(v18241.w, v19679, v19461), v18244.x, 0.5f);
            float v19685 = select(v19450, v19684, asfloat(v19635));
            float4 v19686 = image24.SampleLevel(filter6, float2(select(v19450, v19682, v19559), v19685), 0.0f);
            float v19689 = select(v19450, (v19664 + v19670), v19670);
            float v19690 = select(v19450, v19686.x, v19559);
            v19692 = v19689;
            v19693 = v19690;
        }
        else
        {
            v19692 = v19670;
            v19693 = v19559;
        }
        bool v19696 = select((abs(v19693) > 0.0f), v19440, true);

        float v19715;
        uint v19716;
        if (v19696)
        {
            uint v19713 = select(v19450, 0u, v19635);
            v19715 = v19477;
            v19716 = v19713;
        }
        else
        {
            float4 v19701 = constants0[131u];
            float4 v19703 = constants0[169u];
            float v19706 = saturate(((v19477 - v17740.x) * v17740.z)) - (-0.05f + v19701.w);
            float v19709 = saturate(mad(-20.0f, v19706, 1.0f)) * v19693;
            uint v19711 = asuint((v19703.w * v19709));
            v19715 = v19709;
            v19716 = v19711;
        }
        uint v19717 = asuint(v19535);
        uint v19718 = asuint(v19538);
        uint v19719 = asuint(v19541);
        float v19721 = asfloat(v19716);
        float v19725 = v179.x + v19463;
        float v19726 = select(v19450, v19725, v19463);
        float v19727 = v179.y + v19461;
        float v19728 = select(v19450, v19727, v19461);
        float v19729 = v179.z + v19465;
        float v19730 = select(v19450, v19729, v18358);
        float v19732 = select(v19450, mad(v18353.z, v19721, v19669), v19669);
        float v19733 = max((v18349.x * v19721), (v18349.y * v19721));
        float v19736 = select(v19450, mad(v18353.y, v19721, v19667), v19667);
        precise float v19737 = v19727 * v18366;
        precise float v19740 = v19725 * v18366;
        precise float v19743 = v19729 * v18366;
        float v19746 = v19692 + max(v19733, (v18349.z * v19721));
        float v19748 = select(v19450, mad(v18353.x, v19721, v19662), v19662);
        float v19749 = mad(select((v19727 == 0.0f), 0.0f, v19737), 0.5f, 0.5f);
        float v19751 = select(v19450, saturate(v19749), v19650);
        uint v19752 = asuint(v19751);
        float v19753 = mad(select((v19725 == 0.0f), 0.0f, v19740), 0.5f, 0.5f);
        float v19755 = select(v19450, saturate(v19753), v19693);
        uint v19756 = asuint(v19755);
        float v19757 = mad(select((v19729 == 0.0f), 0.0f, v19743), 0.5f, 0.5f);
        float v19759 = select(v19450, saturate(v19757), v19665);
        uint v19760 = asuint(v19759);
        float v19761 = v19746 + v19552;
        float v19762 = select(v19450, v19761, v19715);
        uint v19763 = asuint(v19762);
        float v19765 = select(v19450, mad(v18115.y, v19746, v19566), v19566);
        uint v19766 = asuint(v19765);
        bool v19767 = 0.0f < v19751;
        bool v19768 = 0.0f < v19755;
        bool v19769 = 0.0f < v19759;
        uint v19770 = select(v19450, 0u, asuint(v19552));
        float v19772 = select(v19450, mad(v18349.z, v19721, v19660), v19660);
        uint v19773 = asuint(v19772);
        float v19775 = select(v19450, mad(v18349.y, v19721, v19658), v19658);
        uint v19776 = asuint(v19775);
        float v19778 = select(v19450, mad(v18349.x, v19721, v19656), v19656);
        float v19779 = select(v19450, v19761, v19692);
        bool v19782 = select(and(v19769, and(v19768, v19767)), v19440, true);
        bool v19794 = 1.0f > v19759;
        bool v19793 = 1.0f > v19751;
        bool v19792 = 1.0f > v19755;
        bool v19800 = and(v19793, v19792);
        bool v19801 = and(v19794, v19800);
        bool v19802 = select(v19801, v19782, true);
        bool v19803 = !v19802;
        uint bounds19789 = votePair(wave, 104u, (!v19782), v19803);

        float v20466, v20467, v20468, v20469;
        uint v20470, v20471, v20472, v20473, v20474, v20475;
        uint v20476, v20477;
        float v20478;
        uint v20479, v20480, v20481, v20482;
        if ((bounds19789 & 1u) == 0u)
        {
            v20466 = v19732;
            v20467 = v19736;
            v20468 = v19748;
            v20469 = v19778;
            v20470 = v19776;
            v20471 = v19773;
            v20472 = v19717;
            v20473 = v19718;
            v20474 = v19719;
            v20475 = v19766;
            v20476 = v19763;
            v20477 = v19770;
            v20478 = v19779;
            v20479 = v19716;
            v20480 = v19756;
            v20481 = v19752;
            v20482 = v19760;
        }
        else
        {
            bool v19797 = and(v19769, and(v19768, and(v19767, v19450)));
            uint v19798 = select(v19797, 0u, v19770);
            float v19799 = select(v19797, v19762, v19779);
            if ((bounds19789 & 2u) == 0u)
            {
                v20466 = v19732;
                v20467 = v19736;
                v20468 = v19748;
                v20469 = v19778;
                v20470 = v19776;
                v20471 = v19773;
                v20472 = v19717;
                v20473 = v19718;
                v20474 = v19719;
                v20475 = v19766;
                v20476 = v19763;
                v20477 = v19798;
                v20478 = v19799;
                v20479 = v19716;
                v20480 = v19756;
                v20481 = v19752;
                v20482 = v19760;
            }
            else
            {
                // Test the two mask slices for this cell in increasing bit order.
                uint v19812 = asuint(v19653);
                bool inSecondVolume19815 = and(v19794, and(v19793, and(v19792, v19797)));
                float v19819 = v18346.x + -1.0f;
                float v19826 = min(v19819, float(uint((v18346.x * v19755))));
                float v19827 = min(v19819, float(uint((v18346.x * v19751))));
                float v19828 = min(v19819, float(uint((v18346.x * v19759))));
                uint v19831 = select(inSecondVolume19815, uint(v19826), v19716);
                uint v19833 = select(inSecondVolume19815, uint(v19827), v19756);
                uint v19834 = uint((v19828 * 2.0f));
                uint v19835 = select(inSecondVolume19815, 0u, v19798);
                float v19836 = select(inSecondVolume19815, v19762, v19799);
                uint v19838 = 0u;
                float v19839 = v19732;
                float v19840 = v19736;
                float v19841 = v19748;
                float v19842 = v19778;
                uint v19843 = v19776;
                uint v19844 = v19773;
                uint v19845 = v19717;
                uint v19846 = v19718;
                uint v19847 = v19719;
                uint v19848 = v19766;
                uint v19849 = v19763;
                uint v19850 = v19835;
                float v19851 = v19836;
                uint v19852 = v19760;
                uint v19853 = v19812;

                float v20444, v20445, v20446, v20447;
                uint v20448, v20449, v20450, v20451, v20452, v20453;
                uint v20454, v20455;
                float v20456;
                uint v20457;
                [loop] while (true)
                {
                    uint v19855 = select(inSecondVolume19815, (v19838 + v19834), v19852);
                    uint4 v19856 = lightMasks.Load(int4(v19831, v19833, v19855, 0u));
                    uint union20116 = combinedMask(wave, 112u, v19838, select(inSecondVolume19815, v19856.x, 0u));

                    uint v20458;
                    if (union20116 == 0u)
                    {
                        uint v20442 = select(inSecondVolume19815, v19856.x, v19852);
                        v20444 = v19839;
                        v20445 = v19840;
                        v20446 = v19841;
                        v20447 = v19842;
                        v20448 = v19843;
                        v20449 = v19844;
                        v20450 = v19845;
                        v20451 = v19846;
                        v20452 = v19847;
                        v20453 = v19848;
                        v20454 = v19849;
                        v20455 = v19850;
                        v20456 = v19851;
                        v20457 = v20442;
                        v20458 = v19853;
                    }
                    else
                    {
                        uint v20119 = select(inSecondVolume19815, union20116, v19853);
                        uint v20120 = v19838 << 5u;
                        uint v20122 = 0u;
                        float v20123 = v19839;
                        float v20124 = v19840;
                        float v20125 = v19841;
                        float v20126 = v19842;
                        uint v20127 = v19843;
                        uint v20128 = v19844;
                        uint v20129 = v19845;
                        uint v20130 = v19846;
                        uint v20131 = v19847;
                        uint v20132 = v19848;
                        uint v20133 = v19849;
                        uint v20134 = v19850;
                        float v20135 = v19851;
                        uint v20136 = v20119;
                        uint remaining20121 = union20116;

                        float v20392;
                        uint v20393, v20394, v20395, v20396, v20397, v20398;
                        float v20411;
                        uint v20415;
                        float v20417, v20420, v20423;
                        uint v20427, v20432;
                        [loop] while (true)
                        {
                            uint v20165 = uint(firstbitlow(remaining20121));
                            uint v20166 = v20165 + v20120;
                            uint v20168 = v20166 * 9u;
                            uint v20170 = select(inSecondVolume19815, ((v20166 << 1u) | 1u), v20136);
                            float4 v20172 = lightTable[min(v20170, 0x07ffffffu)];
                            float v20173 = v20172.x;
                            float v20174 = v20172.y;
                            float v20175 = v20172.z;
                            uint v20194;
                            float3 localPosition = toVolumeSpace(lightRecords, v18344, v20168,
                                float3(v19726, v19728, v19730), v20194);
                            float v20289 = localPosition.y;
                            float v20295 = localPosition.z;
                            float v20300 = localPosition.x;
                            float v20319, v20320, v20321;

                            if (((v20194 >> 2u) & 1u) != 1u)
                            {
                                float v20314 = mad(v20300, v20300, mad(v20295, v20295, (v20289 * v20289)));
                                float v20317 = select((1.0f > sqrt(v20314)), 1.0f, 0.0f);
                                v20319 = v20317;
                                v20320 = v20317;
                                v20321 = v20317;
                            }
                            else
                            {
                                float v20304 = select((abs(v20300) < 1.0f), 1.0f, 0.0f);
                                float v20307 = select((abs(v20289) < 1.0f), 1.0f, 0.0f);
                                float v20310 = select((abs(v20295) < 1.0f), 1.0f, 0.0f);
                                v20319 = v20310;
                                v20320 = v20307;
                                v20321 = v20304;
                            }
                            uint v20323 = select(inSecondVolume19815, asuint(v20173), v20136);
                            float v20328 = ((0.003921569f * v20321) * v20320) * v20319;
                            uint v20331 = min(((((v20168 + 1447u) << 4u) + v18344) | 12u), 0x7fffffc0u);
                            uint v20339 = (v20194 >> 8u) & 31u;
                            float v20341 = v20328 * float((lightRecords.Load(v20331) & 255u));
                            float v20343 = v20341 * v20175;
                            float v20344 = v20341 * v20174;
                            float v20345 = asfloat(v20323);
                            float v20346 = v20341 * v20345;
                            float v20347 = select(inSecondVolume19815, v20346, v20345);

                            float v20399, v20400, v20401, v20402, v20403;
                            if ((v20194 & 3u) == 0u)
                            {
                                uint v20390 = asuint(v20347);
                                v20392 = v20126;
                                v20393 = v20127;
                                v20394 = v20128;
                                v20395 = v20129;
                                v20396 = v20130;
                                v20397 = v20131;
                                v20398 = v20390;
                                v20399 = v20344;
                                v20400 = v20343;
                                v20401 = 0.0f;
                                v20402 = 0.0f;
                                v20403 = 0.0f;
                            }
                            else
                            {
                                float v20349 = 1.0f - v20341;
                                precise float v20353 = 0.0f - v20135;
                                precise float v20355 = 0.0f - asfloat(v20132);
                                float v20356 = asfloat(v20131);
                                float v20358 = select(inSecondVolume19815, (v20349 * v20356), v20356);
                                uint v20359 = asuint(v20358);
                                float v20360 = asfloat(v20130);
                                float v20362 = select(inSecondVolume19815, (v20349 * v20360), v20360);
                                uint v20363 = asuint(v20362);
                                float v20364 = asfloat(v20129);
                                float v20366 = select(inSecondVolume19815, (v20349 * v20364), v20364);
                                uint v20367 = asuint(v20366);
                                precise float v20369 = 0.0f - asfloat(v20133);
                                float v20370 = -v20341;
                                float v20372 = select(inSecondVolume19815, mad(v20370, v20126, v20126), v20126);
                                float v20373 = asfloat(v20127);
                                float v20375 = select(inSecondVolume19815, mad(v20370, v20373, v20373), v20373);
                                uint v20376 = asuint(v20375);
                                float v20377 = asfloat(v20128);
                                float v20379 = select(inSecondVolume19815, mad(v20370, v20377, v20377), v20377);
                                uint v20380 = asuint(v20379);
                                float v20382 = select(inSecondVolume19815, ((v20346 - v20125) * v20341), v20345);
                                uint v20383 = asuint(v20382);
                                float v20384 = (v20344 - v20124) * v20341;
                                float v20385 = (v20343 - v20123) * v20341;
                                float v20386 = v20353 * v20341;
                                float v20387 = v20355 * v20341;
                                float v20388 = v20369 * v20341;
                                v20392 = v20372;
                                v20393 = v20376;
                                v20394 = v20380;
                                v20395 = v20367;
                                v20396 = v20363;
                                v20397 = v20359;
                                v20398 = v20383;
                                v20399 = v20384;
                                v20400 = v20385;
                                v20401 = v20387;
                                v20402 = v20386;
                                v20403 = v20388;
                            }
                            uint v20405 = 1u << (v20165 & 31u);
                            float v20407 = asfloat(v20134);
                            v20411 = select(inSecondVolume19815, (v20135 + v20402), v20135);
                            float v20412 = asfloat(v20132);
                            float v20414 = select(inSecondVolume19815, (v20412 + v20401), v20412);
                            v20415 = asuint(v20414);
                            v20417 = select(inSecondVolume19815, (v20123 + v20400), v20123);
                            v20420 = select(inSecondVolume19815, (v20124 + v20399), v20124);
                            v20423 = select(inSecondVolume19815, (v20125 + asfloat(v20398)), v20125);
                            float v20424 = asfloat(v20133);
                            float v20426 = select(inSecondVolume19815, (v20403 + v20424), v20424);
                            v20427 = asuint(v20426);
                            float v20429 = mad((0.032258064f * (-1.0f + v20407)), float(v20339), (1.0f - v20407));
                            float v20431 = select(inSecondVolume19815, mad(v20429, v20341, v20407), v20407);
                            v20432 = asuint(v20431);
                            uint v20433 = v20122 + 1u;
                            bool v20435 = or((remaining20121 == v20405), (v20433 >= 4096u));
                            if (v20435) break;
                            uint v20437 = v20405 ^ remaining20121;
                            uint v20438 = select(inSecondVolume19815, v20437, v20398);
                            v20122 = v20433;
                            v20123 = v20417;
                            v20124 = v20420;
                            v20125 = v20423;
                            v20126 = v20392;
                            v20127 = v20393;
                            v20128 = v20394;
                            v20129 = v20395;
                            v20130 = v20396;
                            v20131 = v20397;
                            v20132 = v20415;
                            v20133 = v20427;
                            v20134 = v20432;
                            v20135 = v20411;
                            v20136 = v20438;
                            remaining20121 = v20437;
                        }
                        uint v20440 = select(inSecondVolume19815, 0u, v19852);
                        v20444 = v20417;
                        v20445 = v20420;
                        v20446 = v20423;
                        v20447 = v20392;
                        v20448 = v20393;
                        v20449 = v20394;
                        v20450 = v20395;
                        v20451 = v20396;
                        v20452 = v20397;
                        v20453 = v20415;
                        v20454 = v20427;
                        v20455 = v20432;
                        v20456 = v20411;
                        v20457 = v20440;
                        v20458 = v20398;
                    }
                    uint v20459 = v19838 + 1u;
                    if (v20459 == 2u) break;
                    v19838 = v20459;
                    v19839 = v20444;
                    v19840 = v20445;
                    v19841 = v20446;
                    v19842 = v20447;
                    v19843 = v20448;
                    v19844 = v20449;
                    v19845 = v20450;
                    v19846 = v20451;
                    v19847 = v20452;
                    v19848 = v20453;
                    v19849 = v20454;
                    v19850 = v20455;
                    v19851 = v20456;
                    v19852 = v20457;
                    v19853 = v20458;
                }
                uint v20462 = select(inSecondVolume19815, v19834, v19752);
                v20466 = v20444;
                v20467 = v20445;
                v20468 = v20446;
                v20469 = v20447;
                v20470 = v20448;
                v20471 = v20449;
                v20472 = v20450;
                v20473 = v20451;
                v20474 = v20452;
                v20475 = v20453;
                v20476 = v20454;
                v20477 = v20455;
                v20478 = v20456;
                v20479 = v19831;
                v20480 = v19833;
                v20481 = v20462;
                v20482 = v20457;
            }
        }
        float v20483 = asfloat(v20476);
        bool v20484 = 0.0f < v20483;
        float v20485 = rcp(v20483);
        float v20486 = asfloat(v20475);
        precise float v20487 = v20485 * v20486;
        float v20491 = select(v19450, select((v20486 == 0.0f), 0.0f, v20487), asfloat(v20479));
        uint v20492 = asuint(v20491);
        precise float v20493 = v20485 * v20478;
        float v20496 = select(v19450, select((v20478 == 0.0f), 0.0f, v20493), v20478);
        uint v20497 = asuint(v20496);
        uint v20499 = select(v19450, select(v20484, v20492, v20475), v20476);
        uint v20501 = select(v19450, select(v20484, v20497, 0x3f800000u), v20475);
        bool v20504 = select((0.0f == asfloat(v20477)), v19440, true);

        float v20762, v20763, v20764, v20765, v20766;
        uint v20767, v20768, v20769, v20770, v20771, v20772;
        uint v20773, v20774, v20775, v20776, v20777, v20778;
        uint v20779, v20780, v20781;
        if (v20504)
        {
            uint v20755 = asuint(v19558);
            uint v20756 = asuint(v19561);
            uint v20757 = asuint(v19563);
            uint v20758 = select(v19450, 0u, v20497);
            uint v20759 = select(v19450, 0u, v20492);
            uint v20760 = select(v19450, 0u, v20480);
            v20762 = v19465;
            v20763 = v18045;
            v20764 = v19728;
            v20765 = v19726;
            v20766 = v19730;
            v20767 = v20755;
            v20768 = v20756;
            v20769 = v20757;
            v20770 = v20472;
            v20771 = v20473;
            v20772 = v20474;
            v20773 = v19633;
            v20774 = v20501;
            v20775 = v20499;
            v20776 = v20477;
            v20777 = v20758;
            v20778 = v20759;
            v20779 = v20760;
            v20780 = v20481;
            v20781 = v20482;
        }
        else
        {
            float4 v20506 = constants1[33u];
            float4 v20511 = constants1[34u];
            float4 v20516 = constants1[35u];
            float v20527 = mad(v20506.z, v19730, mad(v20506.y, v19728, (v20506.x * v19726)));
            float v20528 = mad(v20511.z, v19730, mad(v20511.y, v19728, (v20511.x * v19726)));
            float v20529 = mad(v20516.z, v19730, mad(v20516.y, v19728, (v20516.x * v19726)));
            float v20530 = v20506.w + v20527;
            float v20531 = v20511.w + v20528;
            float v20532 = v20516.w + v20529;
            float v20533 = mad(v20530, 2.0f, -1.0f);
            float v20535 = mad(v20531, 2.0f, -1.0f);
            bool v20537 = abs(v20533) > 1.0f;
            bool v20539 = abs(v20535) > 1.0f;
            bool v20543 = and(or(v20539, v20537), (!v769));
            float v20544 = select(v20543, 0.0f, v20530);
            uint v20545 = select(v20543, 0x3f800000u, (0x7fffffffu & asuint(v20533)));
            float v20546 = select(v20543, 0.0f, v20531);
            float v20547 = select(v20543, 0.0f, v20529);

            uint v20566;
            float v20567, v20568, v20569;
            if (or(v20539, or(v20537, v769)))
            {
                v20566 = v20545;
                v20567 = v20544;
                v20568 = v20546;
                v20569 = v20547;
            }
            else
            {
                float v20555 = max(asfloat(v20545), asfloat((0x7fffffffu & asuint(v20535))));
                uint v20559 = asuint(saturate((10.0f * (-0.9f + v20555))));
                float4 v20560 = image20.SampleLevel(filter2, float2(v20544, v20546), 1.0f);
                float v20561 = v20560.x;
                float v20562 = v20560.y;
                float v20563 = v20560.z;
                v20566 = v20559;
                v20567 = v20561;
                v20568 = v20562;
                v20569 = v20563;
            }
            float v20574 = asfloat(v20470);
            float v20575 = asfloat(v20471);
            float v20579 = min(v20569, max(0.0f, mad(v20568, v20532, (-v20567))));
            precise float v20581 = 0.25f * log2((0.000125f * v19465));
            float3 v20589 = asfloat(probeData.Load3((1996u + v17735)));
            float4 v20593 = constants0[134u];
            float4 v20595 = constants0[148u];
            float4 v20598 = constants0[161u];
            float4 v20600 = constants0[162u];
            uint4 v20602 = asuint(constants1[3u]);
            float4 v20605 = constants0[68u];
            float4 v20608 = constants0[69u];
            float4 v20613 = ramp21.SampleLevel(filter2, exp2(v20581), 0.0f);
            float v20617 = mad(v20589.z, v19726, v20589.x);
            float v20618 = mad(v20589.z, v19728, v20589.y);
            float v20619 = mad(v20595.z, max(max(v20469, v20574), v20575), -1.0f);
            float v20621 = saturate((v20593.w * v19465));
            float v20622 = asfloat(v19633);
            float v20623 = v20598.z * v20622;
            float v20625 = v20600.w * asfloat(v20473);
            uint v20626 = asuint(v20625);
            float4 v20627 = layers13.SampleLevel(filter2, float3(v20617, v20618, 0.0f), 0.0f);
            uint v20631 = asuint(v20627.z);
            float4 v20632 = layers23.SampleLevel(filter2, float3(v20617, v20618, 0.0f), 0.0f);
            float v20638 = saturate((v20619 * select(isinf(-2.0f), 2.0f, -2.0f)));
            float v20640 = v20600.w * asfloat(v20474);
            precise float v20641 = exp2((-1.442695f * v20579)) + v20605.y;
            float v20642 = saturate(v20641);
            float v20644 = asfloat(params1.Load((1224u + v18078)));
            float v20648 = v20638 * asfloat(v20499);
            float v20652 = asfloat(params2.Load((240u + ((v17732.y >> 2u) & 12u))));
            float v20656 = v20600.w * asfloat(v20472);
            uint v20657 = asuint(v20656);
            float v20660 = mad((-v20648), v20648, 1.0f);
            float v20662 = mad((v20605.z - v20642), asfloat(v20566), v20642);
            uint v20663 = select((v20602.w == 0u), v20501, 0x3f800000u);
            float v20665 = mad((-(v18045 + v18045)), v20648, mad(v20648, v20648, 1.0f));
            float v20667 = v20662 * v20622;
            float v20670 = saturate((1.3333334f * (-0.25f + v20662)));
            float v20674 = v19561 * v20670;
            float v20675 = v19563 * v20670;
            precise float v20676 = v19558 * v20670;
            precise float v20677 = 1.5f * log2(v20665);
            float v20681 = max(min(v20674, 0.0f), min(max(v20674, 0.0f), v20644));
            float v20685 = max(min(v20675, 0.0f), min(max(v20675, 0.0f), v20644));
            float v20689 = max(min(v20676, 0.0f), min(max(v20676, 0.0f), v20644));
            float v20691 = v20681 * v20622;
            uint v20692 = asuint(v20691);
            float v20693 = v20685 * v20622;
            uint v20694 = asuint(v20693);
            float v20695 = v20689 * v20622;
            precise float v20697 = v20660 * rcp(exp2(v20677));
            float v20700 = 0.07957747f * select((v20660 == 0.0f), 0.0f, v20697);
            float v20706 = v20652 * ((v20608.z * v20667) * v20613.z);
            float v20718 = exposure * (0.88622755f * (v20632.x - v20627.x));
            uint v20719 = asuint(v20718);
            float v20720 = exposure * (0.88622755f * (v20632.y - v20627.y));
            float v20722 = exposure * (0.88622755f * (v20632.z - v20627.z));
            float v20723 = mad(v20718, v20621, (exposure * (0.88622755f * v20627.x)));
            float v20724 = mad(v20720, v20621, (exposure * (0.88622755f * v20627.y)));
            float v20725 = mad(v20722, v20621, (exposure * (0.88622755f * v20627.z)));
            uint v20726 = asuint(v20725);
            float v20727 = asfloat(v20501);
            float v20731 = (v20723 * v20727) * v20623;
            float v20732 = (v20724 * v20727) * v20623;
            uint v20733 = asuint(v20732);
            float v20734 = (v20725 * v20727) * v20623;
            uint v20735 = asuint(v20734);
            float v20736 = mad((v20652 * ((v20608.x * v20667) * v20613.x)), v20700, v20731);
            uint v20737 = asuint(v20736);
            float v20739 = mad((v20652 * ((v20608.y * v20667) * v20613.y)), v20700, v20732);
            uint v20740 = asuint(v20739);
            float v20743 = mad(v20706, v20700, v20734);
            float v20747 = asfloat(v20663);
            float v20748 = mad(v20693, v20747, mad(v20736, v20469, (v20640 * v20731)));
            uint v20749 = asuint(v20748);
            float v20750 = mad(v20691, v20747, mad(v20739, v20574, (v20625 * v20732)));
            uint v20751 = asuint(v20750);
            float v20752 = mad(v20695, v20747, mad(v20743, v20575, (v20656 * v20734)));
            uint v20753 = asuint(v20752);
            v20762 = v20743;
            v20763 = v20700;
            v20764 = v20706;
            v20765 = v20640;
            v20766 = v20695;
            v20767 = v20694;
            v20768 = v20692;
            v20769 = v20737;
            v20770 = v20657;
            v20771 = v20626;
            v20772 = v20740;
            v20773 = v20733;
            v20774 = v20735;
            v20775 = v20663;
            v20776 = v20719;
            v20777 = v20753;
            v20778 = v20751;
            v20779 = v20749;
            v20780 = v20726;
            v20781 = v20631;
        }
        float v20782 = -1.442695f * v19454;
        float v20790 = exp2((v20782 * v20468));
        float v20791 = select(v19450, v20790, v20763);
        float v20792 = exp2((v20782 * v20467));
        float v20793 = select(v19450, v20792, v20764);
        float v20794 = exp2((v20782 * v20466));
        float v20795 = select(v19450, v20794, v20762);
        precise float v20796 = 1.0f - v20790;
        precise float v20797 = 1.0f - v20792;
        float v20800 = v20796 * asfloat(v20779);
        float v20801 = select(v19450, v20800, v20467);
        precise float v20802 = 1.0f - v20794;
        float v20805 = v20797 * asfloat(v20778);
        uint v20807 = asuint(select(v19450, v20805, v20468));
        float v20808 = v20800 * rcp(max(1e-06f, v20468));
        float v20809 = select(v19450, v20808, v20765);
        float v20811 = v20802 * asfloat(v20777);
        uint v20813 = asuint(select(v19450, v20811, v20766));
        float v20814 = v20805 * rcp(max(1e-06f, v20467));
        float v20815 = select(v19450, v20814, v19454);
        float v20817 = select(v19450, mad(v20808, v19407, v19434), v19434);
        uint v20818 = asuint(v20817);
        precise float v20819 = v20790 * v19407;
        float v20823 = select(or((v20790 == 0.0f), (v19407 == 0.0f)), 0.0f, v20819);
        float v20824 = select(v19450, v20823, v19407);
        float v20825 = v20811 * rcp(max(1e-06f, v20466));
        float v20826 = select(v19450, v20825, v20466);
        float v20828 = select(v19450, mad(v20814, v19409, v19436), v19436);
        uint v20829 = asuint(v20828);
        precise float v20830 = v20792 * v19409;
        float v20834 = select(or((v20792 == 0.0f), (v19409 == 0.0f)), 0.0f, v20830);
        uint v20836 = asuint(select(v19450, v20834, v19409));
        float v20838 = select(v19450, mad(v20825, v19411, v19432), v19432);
        uint v20839 = asuint(v20838);
        precise float v20840 = v20794 * v19411;
        float v20844 = select(or((v20794 == 0.0f), (v19411 == 0.0f)), 0.0f, v20840);
        float v20845 = select(v19450, v20844, v19411);
        v20859 = v20795;
        v20860 = v20791;
        v20861 = v20793;
        v20862 = v20809;
        v20863 = v20815;
        v20864 = v20839;
        v20865 = v20826;
        v20866 = v20845;
        v20867 = v20836;
        v20868 = v20824;
        v20869 = v20801;
        v20870 = v20829;
        v20871 = v20818;
        v20872 = v20807;
        v20873 = v20813;
        v20874 = v20469;
        v20875 = v20470;
        v20876 = v20471;
        v20877 = v20767;
        v20878 = v20768;
        v20879 = v20769;
        v20880 = v20770;
        v20881 = v20771;
        v20882 = v20772;
        v20883 = v20773;
        v20884 = v20774;
        v20885 = v20775;
        v20886 = v20776;
        v20887 = v20777;
        v20888 = v20778;
        v20889 = v20779;
        v20890 = v20780;
        v20891 = v20781;
    }
    precise float v20892 = -1.0f + v20866;
    precise float v20893 = -1.0f + v20868;
    float v20894 = select(v17844, v20893, v20859);
    float v20896 = -1.0f + asfloat(v20867);
    float v20897 = select(v17844, v20896, v20860);
    float v20900 = select(v17844, (asfloat(v20871) * v17674), v20869);
    uint v20901 = asuint(v20900);
    float v20904 = select(v17844, (asfloat(v20870) * v17674), v20868);
    uint v20905 = asuint(v20904);
    float v20907 = select(v17844, mad(v20892, v17674, 1.0f), v20861);
    uint v20908 = asuint(v20907);
    float v20910 = select(v17844, mad(v20893, v17674, 1.0f), v20866);
    uint v20911 = asuint(v20910);
    float v20913 = select(v17844, mad(v20896, v17674, 1.0f), v20865);
    uint v20914 = asuint(v20913);
    float v20917 = select(v17844, (asfloat(v20864) * v17674), v20862);
    uint v20918 = asuint(v20917);
    result.v20933 = v20894;
    result.v20934 = v20897;
    result.v20935 = v20908;
    result.v20936 = v20918;
    result.v20937 = v20863;
    result.v20938 = v20864;
    result.v20939 = v20914;
    result.v20940 = v20911;
    result.v20941 = v20867;
    result.v20942 = v20905;
    result.v20943 = v20901;
    result.v20944 = v20870;
    result.v20945 = v20871;
    result.v20946 = v20872;
    result.v20947 = v20873;
    result.v20948 = v20874;
    result.v20949 = v20875;
    result.v20950 = v20876;
    result.v20951 = v20877;
    result.v20952 = v20878;
    result.v20953 = v20879;
    result.v20954 = v20880;
    result.v20955 = v20881;
    result.v20956 = v20882;
    result.v20957 = v20883;
    result.v20958 = v20884;
    result.v20959 = v20885;
    result.v20960 = v20886;
    result.v20961 = v20887;
    result.v20962 = v20888;
    result.v20963 = v20889;
    result.v20964 = v20890;
    result.v20965 = v20891;
    return result;
}

struct ScanSecondLightListResult
{
    uint v23198, v23199, v23200, v23201, v23202, v23203, v23204;
    uint v23205, v23206;
    float v23207;
    uint v23208, v23209, v23210, v23211, v23212, v23213, v23214;
    uint v23215, v23216, v23217, v23218, v23219, v23220, v23221;
    uint v23222, v23223, v23224;
};

ScanSecondLightListResult scanSecondLightList(
    uint wave, uint4 dispatchWords, uint v21246, uint v21247, uint v21248, uint v21249, uint v21250,
    uint v21251, uint v21252, uint v21253, uint v21254, uint v21255, uint v21256, uint v21257,
    uint v21258, uint v21259, uint v21260, bool v21311, uint v21510, uint v21511, uint v21512,
    uint v21513, float v21514, uint v21515, uint v21516, float v21629, float v21631, float v21633,
    float v21687, float v21704, uint v21758, uint v21779, uint v21780, uint v21781, bool v21782,
    uint v21783, uint v21784)
{
    ScanSecondLightListResult result;
    // Walk the eight words of the per-probe mask.
    bool scanLights21795 = select(v21782, false, v21311);
    uint v21796 = select(scanLights21795, 0u, v21781);
    float v21798 = select(scanLights21795, (5e-06f * v21704), v21687);
    float v21800 = select(scanLights21795, (0.025f * v21704), v21704);
    uint v21801 = select(scanLights21795, 0u, v21783);
    uint v21802 = select(scanLights21795, 0u, v21784);
    uint v21804 = 0u;
    uint v21805 = v21796;
    uint v21806 = v21801;
    uint v21807 = v21802;
    uint v21808 = v21510;
    uint v21809 = v21511;
    uint v21810 = v21512;
    uint v21811 = v21513;
    float v21812 = v21514;
    uint v21813 = v21515;
    uint v21814 = v21516;
    uint v21815 = v21246;
    uint v21816 = v21247;
    uint v21817 = v21248;
    uint v21818 = v21249;
    uint v21819 = v21250;
    uint v21820 = v21251;
    uint v21821 = v21252;
    uint v21822 = v21253;
    uint v21823 = v21254;
    uint v21824 = v21255;
    uint v21825 = v21256;
    uint v21826 = v21257;
    uint v21827 = v21258;
    uint v21828 = v21259;
    uint v21829 = v21260;

    uint v21852, v23165, v23166, v23167, v23168, v23169;
    uint v23170;
    float v23171;
    uint v23172, v23173, v23174, v23175, v23176, v23177;
    uint v23178, v23179, v23180, v23181, v23182, v23183;
    uint v23184, v23185, v23186, v23187, v23188;
    [loop] while (true)
    {
        uint v21853;
        if (v21804 == 0u)
        {
            uint v21850 = select(scanLights21795, v21779, v21808);
            v21852 = v21850;
            v21853 = v21809;
        }
        else
        {
            uint v21835 = (1u << ((v21804 + 0xffffffffu) & 31u)) & v21780;

            uint v21847;
            if (and((0u != v21835), scanLights21795))
            {
                float4 v21843 = values10[min((v21804 + v21758), 0x07ffffffu)];
                uint v21845 = asuint(v21843.x);
                v21847 = v21845;
            }
            else
            {
                uint v21839 = select(scanLights21795, 0u, v21808);
                v21847 = v21839;
            }
            uint v21848 = select(scanLights21795, v21835, v21809);
            v21852 = v21847;
            v21853 = v21848;
        }
        uint union22112 = combinedMask(wave, 128u, v21804, select(scanLights21795, v21852, 0u));
        if (union22112 == 0u)
        {
            v23165 = v21805;
            v23166 = v21806;
            v23167 = v21807;
            v23168 = v21853;
            v23169 = v21810;
            v23170 = v21811;
            v23171 = v21812;
            v23172 = v21813;
            v23173 = v21814;
            v23174 = v21815;
            v23175 = v21816;
            v23176 = v21817;
            v23177 = v21818;
            v23178 = v21819;
            v23179 = v21820;
            v23180 = v21821;
            v23181 = v21822;
            v23182 = v21823;
            v23183 = v21824;
            v23184 = v21825;
            v23185 = v21826;
            v23186 = v21827;
            v23187 = v21828;
            v23188 = v21829;
        }
        else
        {
            uint v22115 = select(scanLights21795, union22112, v21853);
            uint v22117 = (v21804 << 5u) + 0xfffffff8u;
            uint v22119 = 0u;
            uint v22120 = v21805;
            uint v22121 = v21806;
            uint v22122 = v21807;
            uint v22123 = v22115;
            uint v22124 = v21810;
            uint v22125 = v21811;
            float v22126 = v21812;
            uint v22127 = v21813;
            uint v22128 = v21814;
            uint v22129 = v21815;
            uint v22130 = v21816;
            uint v22131 = v21817;
            uint v22132 = v21818;
            uint v22133 = v21819;
            uint v22134 = v21820;
            uint v22135 = v21821;
            uint v22136 = v21822;
            uint v22137 = v21823;
            uint v22138 = v21824;
            uint v22139 = v21825;
            uint v22140 = v21826;
            uint v22141 = v21827;
            uint v22142 = v21828;
            uint v22143 = v21829;
            uint remaining22118 = union22112;

            uint v23131, v23132, v23133, v23134, v23135, v23136;
            float v23137;
            uint v23138, v23139, v23140, v23141, v23142, v23143;
            uint v23144, v23145, v23146, v23147, v23148, v23149;
            uint v23150, v23151, v23152, v23153, v23154;
            [loop] while (true)
            {
                uint v22172 = uint(firstbitlow(remaining22118));
                uint v22174 = 1u << (v22172 & 31u);
                uint v22175 = v22174 & v21852;
                if (and((0u != v22175), scanLights21795))
                {
                    uint v22182 = (v22117 + v22172) << 9u;
                    uint v22184 = (dispatchWords.y >> 28u) & 12u;
                    uint v22185 = v22182 + v22184;
                    float3 v22187 = asfloat(data0.Load3(min(v22185, 0x7fffffc0u)));
                    uint v22192 = (v22182 + 16u) + v22184;
                    uint3 v22194 = data0.Load3(min(v22192, 0x7fffffc0u));
                    uint v22198 = 0x7fffffc0u - v22184;
                    uint4 v22201 = data0.Load4((min((v22182 | 32u), v22198) + v22184));
                    float v22207 = f16tof32((v22194.y >> 16u));
                    float v22209 = v22187.y - v21631;
                    float v22210 = v22187.x - v21629;
                    float v22212 = f16tof32((v22201.x >> 16u));
                    float v22214 = f16tof32(v22194.y);
                    float v22217 = f16tof32(v22201.x);
                    float v22221 = f16tof32(v22194.z);
                    float v22222 = mad(v22221, v22221, mad(v22214, v22214, (v22207 * v22207)));
                    float v22223 = v22187.z - v21633;
                    float v22225 = f16tof32(v22201.y);
                    float v22226 = mad(v22225, v22225, mad(v22217, v22217, (v22212 * v22212)));
                    float v22228 = rsqrt(max(v22222, 1.1754944e-38f));
                    float v22229 = mad(v22223, v22223, mad(v22210, v22210, (v22209 * v22209)));
                    float v22231 = rsqrt(max(v22226, 1.1754944e-38f));
                    float v22233 = rsqrt(max(v22229, 1.1754944e-38f));
                    float v22234 = v22228 * v22214;
                    float v22235 = v22228 * v22207;
                    float v22236 = v22228 * v22221;
                    float v22237 = v22231 * v22225;
                    float v22238 = v22231 * v22217;
                    float v22239 = v22231 * v22212;
                    float v22243 = v22233 * v22210;
                    float v22244 = v22233 * v22209;
                    float v22245 = v22233 * v22223;
                    float v22247 = mad(v22238, v22236, (-(v22237 * v22234)));
                    float v22249 = mad(v22237, v22235, (-(v22239 * v22236)));
                    float v22251 = mad(v22239, v22234, (-(v22238 * v22235)));
                    uint v22256 = v22192 >= 0x7fffffc0u ? v22194.x : v22194.z;

                    uint v22438;
                    if ((v22194.z & 0x00020000u) != 0u)
                    {
                        v22438 = 0u;
                    }
                    else
                    {
                        float v22260 = select((((v22256 >> 20u) & 1u) == 1u), 0.0f, 1.0f);

                        float v22421;
                        if ((v22256 & 0x01000000u) == 0u)
                        {
                            v22421 = v22260;
                        }
                        else
                        {
                            uint v22267 = data0.Load(min(((v22182 + 60u) + v22184), 0x7fffffc0u));

                            float v22410 = lightPlaneMask(v22182, v22184, v22267 >> 24u, -float3(v22210, v22209, v22223));
                            float v22417 = select((((v22256 >> 27u) & 1u) == 1u), (1.0f - v22410), v22410);
                            float v22418 = v22260 * v22417;
                            v22421 = v22418;
                        }
                        float v22428 = rcp(max(0.0001f, v21798)) * f16tof32(v22201.w);
                        uint v22430 = v22194.x >> 17u;
                        float v22434 = (f16tof32((32736u & v22430)) * v22421) * saturate(v22428);
                        uint v22435 = asuint(v22434);
                        v22438 = v22435;
                    }
                    uint v22439 = asuint(v22209);
                    float v22441 = f16tof32(v22201.w);
                    uint v22442 = asuint(v22441);
                    uint v22443 = asuint(v22223);
                    uint v22444 = asuint(v22234);
                    uint v22445 = asuint(v22235);
                    uint v22446 = asuint(v22236);
                    float v22447 = f16tof32((v22201.w >> 16u));
                    uint v22448 = asuint(v22447);
                    uint v22449 = asuint(v22237);
                    uint v22450 = asuint(v22238);
                    uint v22451 = asuint(v22239);
                    uint v22452 = asuint(v22243);
                    uint v22453 = asuint(v22244);
                    uint v22454 = asuint(v22245);
                    uint v22455 = asuint(v22247);
                    uint v22456 = asuint(v22249);
                    uint v22457 = asuint(v22251);
                    float v22463 = asfloat(v22438);

                    float v23089;
                    uint v23090, v23091;
                    float v23092;
                    uint v23093, v23094, v23095, v23096, v23097, v23098;
                    uint v23099, v23100, v23101, v23102, v23103, v23104;
                    uint v23105, v23106, v23107, v23108, v23109;
                    float v23110, v23111;
                    if (or((0.0f < v22463), (0.0f > v22463)))
                    {
                        uint v22469 = v22256 >> 30u;
                        float v22472 = f16tof32(v22201.w);
                        float v22473 = v22472 * v22472;
                        float v22475 = mad(v22223, v22236, mad(v22210, v22234, (v22209 * v22235)));
                        float2 v22478 = asfloat(data0.Load2(min(((v22182 + 56u) + v22184), 0x7fffffc0u)));
                        float2 v22486 = asfloat(data0.Load2(min(((v22182 + 88u) + v22184), 0x7fffffc0u)));
                        float v22488 = v22486.y;
                        float v22489 = f16tof32(asuint(v22478.y));

                        float v23051;
                        uint v23052, v23053;
                        float v23054;
                        uint v23055, v23056, v23057, v23058, v23059, v23060;
                        uint v23061, v23062, v23063, v23064, v23065, v23066;
                        uint v23067, v23068, v23069, v23070;
                        float v22684, v22685;
                        uint v22686;
                        float v22687;
                        uint v22688, v22689, v22690, v22691, v22692, v22693;
                        uint v22694, v22695;
                        float v22696;
                        uint v22697, v22699;
                        if (v22469 != 1u)
                        {
                            if (v22469 != 0u)
                            {
                                if (v22469 != 2u)
                                {
                                    float v23030;
                                    uint v23031, v23032;
                                    float v23033;
                                    uint v23034, v23035, v23036, v23037, v23038, v23039;
                                    uint v23040, v23041, v23042, v23043, v23044, v23045;
                                    uint v23046, v23047, v23048, v23049;
                                    if (-0.0f > v22475)
                                    {
                                        float v22711 = -v22210;
                                        float v22718 = mad((-v22247), v22447, mad(v22441, (-v22239), v22209));
                                        float v22719 = mad(v22249, v22447, mad(v22238, v22441, v22210));
                                        float v22720 = -v22223;
                                        float v22721 = mad(v22720, v22237, mad(v22711, v22238, (-(v22209 * v22239))));
                                        float v22722 = mad(v22720, v22251, mad(v22711, v22249, (-(v22209 * v22247))));
                                        float v22723 = mad(v22247, v22447, mad(v22239, v22441, v22209));
                                        float v22725 = mad((-v22251), v22447, mad(v22441, (-v22237), v22223));
                                        uint4 v22727 = data0.Load4(min(v22185, 0x7fffffc0u));
                                        uint4 v22730 = data0.Load4(min(v22192, 0x7fffffc0u));
                                        bool v22732 = 0.0f <= v22721;
                                        float v22733 = -v22722;
                                        float v22734 = -v22209;
                                        bool v22738 = 0.0f <= v22722;
                                        uint v22740 = select(v22732, v22442, (v22442 ^ 0x80000000u));
                                        float v22746 = -asfloat(v22740);
                                        float v22747 = mad(v22746, v22239, mad(v22733, v22247, v22734));
                                        float v22748 = mad(v22746, v22238, mad(v22733, v22249, v22711));
                                        float v22749 = mad(v22746, v22237, mad(v22733, v22251, v22720));
                                        float v22751 = mad(v22237, v22441, (-(v22251 * v22447)));
                                        float v22752 = (v22486.x * v22463) * saturate(mad(v22229, v22489, v22478.x));
                                        float v22755 = f16tof32(v22727.w) * v22229;
                                        float v22760 = mad(v22749, v22749, mad(v22748, v22748, (v22747 * v22747)));
                                        float v22762 = rsqrt(max(v22760, 1.1754944e-38f));
                                        float v22769 = mad(v22239, v22441, (-(v22247 * v22447)));
                                        float v22770 = -v22721;
                                        float v22772 = mad((v22762 * v22748), v22238, ((v22762 * v22747) * v22239));
                                        uint v22775 = asuint(mad((v22762 * v22749), v22237, v22772));
                                        float v22779 = mad(v22238, v22441, (-(v22249 * v22447)));
                                        uint v22784 = select(v22738, v22448, (v22448 ^ 0x80000000u));
                                        float v22786 = mad((-v22249), v22447, mad(v22441, (-v22238), v22210));
                                        float v22787 = mad(v22251, v22447, mad(v22237, v22441, v22223));
                                        uint v22789 = select(v22732, (v22775 ^ 0x80000000u), v22775);
                                        float v22791 = -asfloat(v22784);
                                        float v22792 = mad(v22791, v22247, mad(v22770, v22239, v22734));
                                        float v22793 = mad(v22791, v22249, mad(v22770, v22238, v22711));
                                        float v22794 = mad(v22791, v22251, mad(v22770, v22237, v22720));
                                        float v22799 = mad(asfloat(v22789), f16tof32(v22730.w), f16tof32((v22730.w >> 16u)));
                                        float v22800 = saturate(v22799);
                                        uint v22801 = asuint(v22800);
                                        float v22803 = saturate(mad((-v22755), v22755, 1.0f)) * v22800;
                                        float v22805 = mad(v22794, v22794, mad(v22793, v22793, (v22792 * v22792)));
                                        float v22807 = rsqrt(max(v22805, 1.1754944e-38f));
                                        float v22813 = mad((v22807 * v22793), v22249, ((v22807 * v22792) * v22247));
                                        float v22816 = v22751 + v22223;
                                        float v22817 = v22223 - v22751;
                                        uint v22819 = asuint(mad((v22807 * v22794), v22251, v22813));
                                        float v22820 = mad(v22725, v22725, mad(v22786, v22786, (v22718 * v22718)));
                                        float v22821 = v22769 + v22209;
                                        float v22822 = v22779 + v22210;
                                        float v22824 = v22209 - v22769;
                                        float v22826 = rsqrt(max(v22820, 1.1754944e-38f));
                                        float v22828 = v22210 - v22779;
                                        float v22829 = mad(v22787, v22787, mad(v22719, v22719, (v22723 * v22723)));
                                        uint v22831 = select(v22738, (v22819 ^ 0x80000000u), v22819);
                                        float v22834 = rsqrt(max(v22829, 1.1754944e-38f));
                                        float v22839 = mad(asfloat(v22831), f16tof32(v22201.z), f16tof32((v22201.z >> 16u)));
                                        float v22840 = saturate(v22839);
                                        uint v22841 = asuint(v22840);
                                        float v22842 = v22826 * v22786;
                                        float v22844 = mad(v22816, v22816, mad(v22822, v22822, (v22821 * v22821)));
                                        float v22845 = v22826 * v22718;
                                        float v22846 = v22826 * v22725;
                                        float v22847 = v22803 * v22840;
                                        float v22850 = rsqrt(max(v22844, 1.1754944e-38f));
                                        float v22851 = v22834 * v22787;
                                        float v22853 = mad(v22817, v22817, mad(v22828, v22828, (v22824 * v22824)));
                                        float v22855 = rsqrt(max(v22853, 1.1754944e-38f));
                                        float v22856 = v22850 * v22822;
                                        float v22857 = v22850 * v22821;
                                        float v22858 = v22850 * v22816;
                                        float v22859 = v22834 * v22719;
                                        float v22860 = v22834 * v22723;
                                        float v22864 = v22855 * v22828;
                                        float v22865 = v22855 * v22824;
                                        float v22866 = v22855 * v22817;
                                        float v22868 = mad(v22858, v22845, (-(v22857 * v22846)));
                                        float v22871 = mad(v22859, v22858, (-(v22851 * v22856)));
                                        float v22874 = mad(v22857, v22842, (-(v22856 * v22845)));
                                        float v22876 = mad(v22856, v22846, (-(v22858 * v22842)));
                                        float v22878 = mad(v22851, v22857, (-(v22860 * v22858)));
                                        float v22881 = mad(v22860, v22856, (-(v22859 * v22857)));
                                        float v22884 = mad(v22864, v22851, (-(v22866 * v22859)));
                                        float v22887 = mad(v22866, v22860, (-(v22865 * v22851)));
                                        float v22890 = mad(v22865, v22859, (-(v22864 * v22860)));
                                        float v22893 = mad(v22865, v22846, (-(v22866 * v22845)));
                                        float v22897 = mad(v22866, v22842, (-(v22864 * v22846)));
                                        float v22900 = mad(v22864, v22845, (-(v22865 * v22842)));
                                        float v22906 = mad(v22874, v22874, mad(v22868, v22868, (v22876 * v22876)));
                                        float v22907 = mad(v22881, v22881, mad(v22878, v22878, (v22871 * v22871)));
                                        float v22908 = mad(v22890, v22890, mad(v22887, v22887, (v22884 * v22884)));
                                        float v22910 = rsqrt(max(v22906, 1.1754944e-38f));
                                        float v22912 = rsqrt(max(v22907, 1.1754944e-38f));
                                        float v22913 = v22910 * v22868;
                                        float v22914 = v22910 * v22876;
                                        uint v22915 = asuint(v22914);
                                        float v22918 = rsqrt(max(v22908, 1.1754944e-38f));
                                        float v22919 = v22910 * v22874;
                                        float v22920 = v22912 * v22871;
                                        float v22921 = v22912 * v22878;
                                        float v22923 = v22912 * v22881;
                                        float v22925 = mad(v22900, v22900, mad(v22893, v22893, (v22897 * v22897)));
                                        float v22926 = v22918 * v22884;
                                        float v22927 = v22918 * v22887;
                                        float v22929 = v22918 * v22890;
                                        float v22930 = rsqrt(v22925);
                                        uint v22931 = asuint(v22930);
                                        float v22933 = mad(v22919, v22923, mad(v22913, v22921, (v22914 * v22920)));
                                        float v22935 = mad(-2.0f, v22800, 3.0f);
                                        uint v22936 = asuint(v22935);
                                        float v22937 = abs(v22933);
                                        precise float v22940 = v22930 * v22897;
                                        float v22942 = select((v22897 == 0.0f), 0.0f, v22940);
                                        precise float v22943 = v22930 * v22893;
                                        float v22945 = select((v22893 == 0.0f), 0.0f, v22943);
                                        float v22946 = mad(v22923, v22929, mad(v22921, v22927, (v22920 * v22926)));
                                        uint v22947 = asuint(v22946);
                                        float v22948 = mad(mad(-0.0043601324f, v22937, 0.019467467f), v22937, -0.045130268f);
                                        precise float v22949 = v22930 * v22900;
                                        float v22951 = select((v22900 == 0.0f), 0.0f, v22949);
                                        float v22958 = abs(v22946);
                                        float v22961 = mad(mad(v22948, v22937, 0.08797309f), v22937, -0.21453293f);
                                        float v22962 = sqrt((1.0f - v22937));
                                        float v22963 = mad(v22929, v22951, mad(v22927, v22945, (v22926 * v22942)));
                                        float v22964 = mad(mad(-0.0043601324f, v22958, 0.019467467f), v22958, -0.045130268f);
                                        float v22965 = mad(v22951, v22919, mad(v22945, v22913, (v22942 * v22914)));
                                        float v22966 = mad(v22961, v22937, 1.5707964f);
                                        float v22968 = abs(v22963);
                                        float v22971 = abs(v22965);
                                        float v22973 = mad(v22840, -2.0f, 3.0f);
                                        uint v22974 = asuint(v22973);
                                        float v22976 = mad(mad(-0.0043601324f, v22968, 0.019467467f), v22968, -0.045130268f);
                                        float v22980 = mad(mad(v22964, v22958, 0.08797309f), v22958, -0.21453293f);
                                        float v22983 = mad(mad(-0.0043601324f, v22971, 0.019467467f), v22971, -0.045130268f);
                                        float v22984 = sqrt((1.0f - v22958));
                                        float v22985 = mad(v22980, v22958, 1.5707964f);
                                        float v22986 = mad(mad(v22976, v22968, 0.08797309f), v22968, -0.21453293f);
                                        float v22988 = sqrt((1.0f - v22968));
                                        uint v22989 = asuint(v22988);
                                        bool v22990 = -0.0f > v22946;
                                        float v22991 = select((-0.0f > v22933), (v22966 * v22962), mad((-v22966), v22962, 3.1415927f));
                                        float v22993 = mad(v22986, v22968, 1.5707964f);
                                        float v22994 = (v22752 * v22935) * v22973;
                                        uint v22995 = asuint(v22994);
                                        float v22996 = v22985 * v22984;
                                        uint v22997 = asuint(v22996);
                                        float v22999 = mad((-v22985), v22984, 3.1415927f);
                                        float v23001 = mad(mad(v22983, v22971, 0.08797309f), v22971, -0.21453293f);
                                        float v23002 = sqrt((1.0f - v22971));
                                        float v23003 = v22994 * (v22847 * v22847);
                                        float v23004 = v22993 * v22988;
                                        uint v23005 = asuint(v23004);
                                        uint v23006 = select(v22990, v22997, asuint(v22999));
                                        float v23010 = mad(v23001, v22971, 1.5707964f);
                                        uint v23011 = asuint(v23010);
                                        float v23013 = (-6.2831855f + v22991) + select(v22990, v22996, v22999);
                                        uint v23014 = asuint(v23013);
                                        float v23015 = v23010 * v23002;
                                        uint v23016 = asuint(v23015);
                                        float v23018 = mad((-v23010), v23002, 3.1415927f);
                                        uint v23019 = asuint(v23018);
                                        float v23021 = select((-0.0f > v22963), v23004, mad((-v22993), v22988, 3.1415927f));
                                        float v23022 = v23013 + v23021;
                                        float v23024 = v23022 + select((-0.0f > v22965), v23015, v23018);
                                        float v23025 = max(0.0f, v23024);
                                        uint v23026 = asuint(v23025);
                                        uint v23028 = asuint((v23003 * v23025));
                                        v23030 = v23003;
                                        v23031 = v22995;
                                        v23032 = v23026;
                                        v23033 = v23022;
                                        v23034 = v23014;
                                        v23035 = v23019;
                                        v23036 = v23016;
                                        v23037 = v23006;
                                        v23038 = v23011;
                                        v23039 = v22989;
                                        v23040 = v22841;
                                        v23041 = v22974;
                                        v23042 = v22936;
                                        v23043 = v23005;
                                        v23044 = v22997;
                                        v23045 = v22801;
                                        v23046 = v22915;
                                        v23047 = v22931;
                                        v23048 = v22947;
                                        v23049 = v23028;
                                    }
                                    else
                                    {
                                        v23030 = v22229;
                                        v23031 = v22438;
                                        v23032 = v22443;
                                        v23033 = v22210;
                                        v23034 = v22439;
                                        v23035 = v22448;
                                        v23036 = v22457;
                                        v23037 = v22455;
                                        v23038 = v22456;
                                        v23039 = v22442;
                                        v23040 = v22451;
                                        v23041 = v22449;
                                        v23042 = v22446;
                                        v23043 = v22450;
                                        v23044 = v22444;
                                        v23045 = v22445;
                                        v23046 = v22454;
                                        v23047 = v22452;
                                        v23048 = v22453;
                                        v23049 = 0u;
                                    }
                                    v23051 = v23030;
                                    v23052 = v23031;
                                    v23053 = v23032;
                                    v23054 = v23033;
                                    v23055 = v23034;
                                    v23056 = v23035;
                                    v23057 = v23036;
                                    v23058 = v23037;
                                    v23059 = v23038;
                                    v23060 = v23039;
                                    v23061 = v23040;
                                    v23062 = v23041;
                                    v23063 = v23042;
                                    v23064 = v23043;
                                    v23065 = v23044;
                                    v23066 = v23045;
                                    v23067 = v23046;
                                    v23068 = v23047;
                                    v23069 = v23048;
                                    v23070 = v23049;
                                }
                                else
                                {
                                    float4 v22624 = asfloat(data0.Load4(min(v22185, 0x7fffffc0u)));
                                    float v22630 = v22447 * v22235;
                                    float v22631 = v22447 * v22234;
                                    float v22632 = v22447 * v22236;
                                    uint v22633 = asuint(v22632);
                                    float v22636 = mad(v22632, v22632, mad(v22631, v22631, (v22630 * v22630)));
                                    float v22637 = mad(-0.5f, v22447, -0.0f);
                                    float v22638 = mad(v22235, v22637, v22624.y);
                                    float v22639 = mad(v22234, v22637, v22624.x);
                                    float v22640 = mad(v22236, v22637, v22624.z);
                                    float v22643 = v21629 - v22639;
                                    uint v22644 = asuint(v22643);
                                    float v22645 = v21633 - v22640;
                                    uint v22646 = asuint(v22645);
                                    float v22650 = mad(v22643, v22631, ((v21631 - v22638) * v22630));
                                    float v22651 = mad(v22645, v22632, v22650);
                                    uint v22652 = asuint(v22651);
                                    precise float v22653 = v22651 * rcp(v22636);
                                    float v22656 = saturate(select((v22651 == 0.0f), 0.0f, v22653));
                                    uint v22657 = asuint(v22656);
                                    float v22658 = mad(v22656, v22630, (v22638 - v21631));
                                    uint v22659 = asuint(v22658);
                                    float v22661 = mad(v22656, v22631, (v22639 - v21629));
                                    uint v22662 = asuint(v22661);
                                    float v22664 = mad(v22656, v22632, (v22640 - v21633));
                                    float v22666 = mad(v22664, v22664, mad(v22661, v22661, (v22658 * v22658)));
                                    float v22668 = v22666 * f16tof32(asuint(v22624.w));
                                    float v22671 = saturate(mad(v22489, v22666, v22478.x));
                                    uint v22672 = asuint(v22671);
                                    float v22675 = saturate(mad((-v22668), v22668, 1.0f));
                                    float v22676 = rcp((v22666 + v21800));
                                    precise float v22679 = v22473 * v22676;
                                    float v22681 = select((v22473 == 0.0f), 0.0f, v22679);
                                    float v22682 = ((v22675 * v22675) * v22463) * v22671;
                                    v22684 = v22682;
                                    v22685 = v22681;
                                    v22686 = v22672;
                                    v22687 = v22676;
                                    v22688 = v22657;
                                    v22689 = v22659;
                                    v22690 = v22633;
                                    v22691 = v22662;
                                    v22692 = v22652;
                                    v22693 = v22644;
                                    v22694 = v22646;
                                    v22695 = v22449;
                                    v22696 = v22486.x * v22685;
                                    v22697 = asuint(v22696);
                                    v22699 = asuint((v22696 * v22684));
                                    v23051 = v22684;
                                    v23052 = v22697;
                                    v23053 = v22686;
                                    v23054 = v22687;
                                    v23055 = v22688;
                                    v23056 = v22689;
                                    v23057 = v22690;
                                    v23058 = v22691;
                                    v23059 = v22692;
                                    v23060 = v22693;
                                    v23061 = v22694;
                                    v23062 = v22695;
                                    v23063 = v22446;
                                    v23064 = v22450;
                                    v23065 = v22444;
                                    v23066 = v22445;
                                    v23067 = v22454;
                                    v23068 = v22452;
                                    v23069 = v22453;
                                    v23070 = v22699;
                                }
                            }
                            else
                            {
                                uint v22599 = data0.Load(min(((v22182 + 12u) + v22184), 0x7fffffc0u));
                                precise float v22602 = rcp((v22229 + v21800)) * v22473;
                                float v22605 = v22486.x * select((v22473 == 0.0f), 0.0f, v22602);
                                uint v22606 = asuint(v22605);
                                float v22608 = f16tof32(v22599) * v22229;
                                float v22613 = saturate(mad((-v22608), v22608, 1.0f));
                                float v22614 = v22613 * v22613;
                                float v22615 = v22614 * v22463;
                                uint v22616 = asuint(v22615);
                                float v22617 = v22615 * saturate(mad(v22229, v22489, v22478.x));
                                uint v22619 = asuint((v22605 * v22617));
                                v23051 = v22617;
                                v23052 = v22616;
                                v23053 = v22606;
                                v23054 = v22614;
                                v23055 = v22439;
                                v23056 = v22448;
                                v23057 = v22457;
                                v23058 = v22455;
                                v23059 = v22456;
                                v23060 = v22442;
                                v23061 = v22451;
                                v23062 = v22449;
                                v23063 = v22446;
                                v23064 = v22450;
                                v23065 = v22444;
                                v23066 = v22445;
                                v23067 = v22454;
                                v23068 = v22452;
                                v23069 = v22453;
                                v23070 = v22619;
                            }
                        }
                        else
                        {
                            uint v22491 = asuint(v22488);
                            float v22495 = mad(v22235, v22475, (-v22209));
                            float v22500 = mad(v22234, v22475, (-v22210));
                            float v22504 = mad(v22236, v22475, (-v22223));
                            float v22506 = max(0.0f, ((-v22475) - f16tof32((v22491 >> 16u))));
                            float v22513 = saturate((v22506 * f16tof32(v22491)));
                            float v22514 = mad((-v22236), v22245, mad(v22234, (-v22243), (-(v22235 * v22244))));
                            float v22516 = mad(v22504, v22504, mad(v22500, v22500, (v22495 * v22495)));
                            float v22517 = mad(v22513, -2.0f, 3.0f);
                            uint v22518 = asuint(v22517);
                            uint2 v22522 = data0.Load2(min(((v22182 + 64u) + v22184), 0x7fffffc0u));
                            uint4 v22526 = data0.Load4(min(v22185, 0x7fffffc0u));
                            uint4 v22529 = data0.Load4(min(v22192, 0x7fffffc0u));
                            float v22531 = sqrt(v22516);
                            uint v22532 = asuint(v22531);
                            float v22537 = f16tof32((v22522.y >> 16u));
                            float v22538 = f16tof32(v22522.y) - v22537;
                            uint v22539 = asuint(v22538);
                            float v22543 = mad(saturate(v22514), f16tof32(v22529.w), f16tof32((v22529.w >> 16u)));
                            float v22544 = saturate(v22543);
                            uint v22545 = asuint(v22544);
                            float v22546 = 0.003921569f * float((v22522.x >> 24u));
                            float v22548 = saturate(mad(v22229, v22489, v22478.x));
                            uint v22549 = asuint(v22548);
                            float v22551 = f16tof32(v22526.w) * v22229;
                            float v22553 = mad(v22546, v22235, v22209);
                            float v22554 = mad(v22546, v22234, v22210);
                            float v22557 = saturate(mad((-v22551), v22551, 1.0f));
                            float v22558 = mad(v22546, v22236, v22223);
                            float v22559 = -v22544;
                            float v22562 = mad(((v22513 * v22513) * v22538), v22517, v22537);
                            uint v22563 = asuint(v22562);
                            float v22565 = mad(v22559, v22544, mad(v22559, v22544, 3.0f));
                            uint v22566 = asuint(v22565);
                            float v22568 = v22544 * v22544;
                            float v22570 = mad(v22558, v22558, mad(v22554, v22554, (v22553 * v22553)));
                            float v22577 = saturate((v22562 * v22531));
                            float v22578 = (((v22557 * v22557) * v22463) * v22548) * v22544;
                            float v22580 = mad((v22568 * v22568), v22565, mad(v22544, v22559, v22544));
                            uint v22581 = asuint(v22580);
                            float v22583 = mad(v22577, -2.0f, 3.0f);
                            uint v22584 = asuint(v22583);
                            float v22587 = mad((-(v22577 * v22577)), v22583, 1.0f);
                            precise float v22588 = v22473 * rcp(((v22473 + v21800) + v22570));
                            float v22590 = select((v22473 == 0.0f), 0.0f, v22588);
                            float v22591 = (v22578 * v22580) * v22587;
                            v22684 = v22591;
                            v22685 = v22590;
                            v22686 = v22581;
                            v22687 = v22587;
                            v22688 = v22584;
                            v22689 = v22532;
                            v22690 = v22563;
                            v22691 = v22566;
                            v22692 = v22545;
                            v22693 = v22549;
                            v22694 = v22518;
                            v22695 = v22539;
                            v22696 = v22486.x * v22685;
                            v22697 = asuint(v22696);
                            v22699 = asuint((v22696 * v22684));
                            v23051 = v22684;
                            v23052 = v22697;
                            v23053 = v22686;
                            v23054 = v22687;
                            v23055 = v22688;
                            v23056 = v22689;
                            v23057 = v22690;
                            v23058 = v22691;
                            v23059 = v22692;
                            v23060 = v22693;
                            v23061 = v22694;
                            v23062 = v22695;
                            v23063 = v22446;
                            v23064 = v22450;
                            v23065 = v22444;
                            v23066 = v22445;
                            v23067 = v22454;
                            v23068 = v22452;
                            v23069 = v22453;
                            v23070 = v22699;
                        }
                        uint v23074 = v22194.x & 511u;
                        uint v23078 = (v23074 << 4u) + ((dispatchWords.y >> 22u) & 12u);
                        float4 v23079 = asfloat(data3.Load4(v23078));
                        float v23084 = v23079.x * v23079.w;
                        float v23085 = v23079.y * v23079.w;
                        uint v23087 = asuint((v23079.z * v23079.w));
                        v23089 = v23051;
                        v23090 = v23052;
                        v23091 = v23053;
                        v23092 = v23054;
                        v23093 = v23055;
                        v23094 = v23056;
                        v23095 = v23057;
                        v23096 = v23058;
                        v23097 = v23059;
                        v23098 = v23060;
                        v23099 = v23061;
                        v23100 = v23062;
                        v23101 = v23063;
                        v23102 = v23064;
                        v23103 = v23065;
                        v23104 = v23087;
                        v23105 = v23066;
                        v23106 = v23067;
                        v23107 = v23068;
                        v23108 = v23069;
                        v23109 = v23070;
                        v23110 = v23085;
                        v23111 = v23084;
                    }
                    else
                    {
                        v23089 = v22229;
                        v23090 = v22438;
                        v23091 = v22443;
                        v23092 = v22210;
                        v23093 = v22439;
                        v23094 = v22448;
                        v23095 = v22457;
                        v23096 = v22455;
                        v23097 = v22456;
                        v23098 = v22442;
                        v23099 = v22451;
                        v23100 = v22449;
                        v23101 = v22446;
                        v23102 = v22450;
                        v23103 = v22444;
                        v23104 = 0u;
                        v23105 = v22445;
                        v23106 = v22454;
                        v23107 = v22452;
                        v23108 = v22453;
                        v23109 = 0u;
                        v23110 = 0.0f;
                        v23111 = 0.0f;
                    }
                    float v23112 = asfloat(v23109);
                    bool v23113 = 0.0f < v23112;
                    float v23114 = 0.07957747f * v23112;
                    uint v23116 = asuint(select(v23113, v23114, v23089));
                    float v23117 = asfloat(v22122);
                    float v23119 = select(v23113, mad(v23114, v23111, v23117), v23117);
                    uint v23120 = asuint(v23119);
                    float v23121 = asfloat(v22121);
                    float v23123 = select(v23113, mad(v23114, v23110, v23121), v23121);
                    uint v23124 = asuint(v23123);
                    float v23126 = asfloat(v22120);
                    float v23128 = select(v23113, mad(v23114, asfloat(v23104), v23126), v23126);
                    uint v23129 = asuint(v23128);
                    v23131 = v23129;
                    v23132 = v23124;
                    v23133 = v23120;
                    v23134 = v23116;
                    v23135 = v23090;
                    v23136 = v23091;
                    v23137 = v23092;
                    v23138 = v23093;
                    v23139 = v23094;
                    v23140 = v23095;
                    v23141 = v23096;
                    v23142 = v23097;
                    v23143 = v23098;
                    v23144 = v23099;
                    v23145 = v23100;
                    v23146 = v23101;
                    v23147 = v23102;
                    v23148 = v23103;
                    v23149 = v23104;
                    v23150 = v23105;
                    v23151 = v23106;
                    v23152 = v23107;
                    v23153 = v23108;
                    v23154 = v23109;
                }
                else
                {
                    uint v22179 = select(scanLights21795, v22175, v22123);
                    v23131 = v22120;
                    v23132 = v22121;
                    v23133 = v22122;
                    v23134 = v22179;
                    v23135 = v22124;
                    v23136 = v22125;
                    v23137 = v22126;
                    v23138 = v22127;
                    v23139 = v22128;
                    v23140 = v22129;
                    v23141 = v22130;
                    v23142 = v22131;
                    v23143 = v22132;
                    v23144 = v22133;
                    v23145 = v22134;
                    v23146 = v22135;
                    v23147 = v22136;
                    v23148 = v22137;
                    v23149 = v22138;
                    v23150 = v22139;
                    v23151 = v22140;
                    v23152 = v22141;
                    v23153 = v22142;
                    v23154 = v22143;
                }
                uint v23156 = v22119 + 1u;
                bool v23158 = or((remaining22118 == v22174), (v23156 >= 4096u));
                if (v23158) break;
                uint v23160 = v22174 ^ remaining22118;
                uint v23161 = select(scanLights21795, v23160, v23134);
                v22119 = v23156;
                v22120 = v23131;
                v22121 = v23132;
                v22122 = v23133;
                v22123 = v23161;
                v22124 = v23135;
                v22125 = v23136;
                v22126 = v23137;
                v22127 = v23138;
                v22128 = v23139;
                v22129 = v23140;
                v22130 = v23141;
                v22131 = v23142;
                v22132 = v23143;
                v22133 = v23144;
                v22134 = v23145;
                v22135 = v23146;
                v22136 = v23147;
                v22137 = v23148;
                v22138 = v23149;
                v22139 = v23150;
                v22140 = v23151;
                v22141 = v23152;
                v22142 = v23153;
                v22143 = v23154;
                remaining22118 = v23160;
            }
            v23165 = v23131;
            v23166 = v23132;
            v23167 = v23133;
            v23168 = v23134;
            v23169 = v23135;
            v23170 = v23136;
            v23171 = v23137;
            v23172 = v23138;
            v23173 = v23139;
            v23174 = v23140;
            v23175 = v23141;
            v23176 = v23142;
            v23177 = v23143;
            v23178 = v23144;
            v23179 = v23145;
            v23180 = v23146;
            v23181 = v23147;
            v23182 = v23148;
            v23183 = v23149;
            v23184 = v23150;
            v23185 = v23151;
            v23186 = v23152;
            v23187 = v23153;
            v23188 = v23154;
        }
        uint v23189 = v21804 + 1u;
        if (v23189 == 8u) break;
        v21804 = v23189;
        v21805 = v23165;
        v21806 = v23166;
        v21807 = v23167;
        v21808 = v21852;
        v21809 = v23168;
        v21810 = v23169;
        v21811 = v23170;
        v21812 = v23171;
        v21813 = v23172;
        v21814 = v23173;
        v21815 = v23174;
        v21816 = v23175;
        v21817 = v23176;
        v21818 = v23177;
        v21819 = v23178;
        v21820 = v23179;
        v21821 = v23180;
        v21822 = v23181;
        v21823 = v23182;
        v21824 = v23183;
        v21825 = v23184;
        v21826 = v23185;
        v21827 = v23186;
        v21828 = v23187;
        v21829 = v23188;
    }
    uint v23192 = asuint(v21798);
    uint v23193 = asuint(v21800);
    result.v23198 = v23165;
    result.v23199 = v23166;
    result.v23200 = v23167;
    result.v23201 = v23192;
    result.v23202 = v23193;
    result.v23203 = v21852;
    result.v23204 = v23168;
    result.v23205 = v23169;
    result.v23206 = v23170;
    result.v23207 = v23171;
    result.v23208 = v23172;
    result.v23209 = v23173;
    result.v23210 = v23174;
    result.v23211 = v23175;
    result.v23212 = v23176;
    result.v23213 = v23177;
    result.v23214 = v23178;
    result.v23215 = v23179;
    result.v23216 = v23180;
    result.v23217 = v23181;
    result.v23218 = v23182;
    result.v23219 = v23183;
    result.v23220 = v23184;
    result.v23221 = v23185;
    result.v23222 = v23186;
    result.v23223 = v23187;
    result.v23224 = v23188;
    return result;
}

struct ShadeSecondLayerResult
{
    uint v23470;
    float v23471, v23472, v23473;
    uint v23474;
    float v23475, v23476;
    uint v23477, v23478, v23479;
    float v23480, v23481, v23482;
    uint v23483, v23484, v23485, v23486;
    float v23487;
    uint v23488;
    float v23489, v23490;
    uint v23491, v23492;
    float v23493;
    uint v23494, v23495, v23496, v23497, v23498, v23499, v23500;
    uint v23501, v23502, v23503;
    float v23504;
    uint v23505, v23506, v23507, v23508, v23509, v23510, v23511;
    uint v23512, v23513, v23514, v23515, v23516, v23517, v23518;
    uint v23519, v23520, v23521;
};

ShadeSecondLayerResult shadeSecondLayer(
    uint wave, uint4 dispatchWords, float4 v179, float v288, float v289, float v290, float v424,
    float v426, float exposure, float hitDistance, bool inactive, uint v631, float v634, uint v639,
    float v641, bool v644, bool v645, bool v646, uint probeFlags, uint v766, bool v769, bool nearHit,
    uint recordDescriptor, bool useRecordBias, ByteAddressBuffer lightRecords, float v798, float v805, float v811, float v815,
    float v816, float v824, float v835, float v836, float v848, uint v902, uint v903, uint v904,
    bool v905, bool v926, uint lightGridSize, float inv798, float v17516, uint v17517, uint v17518,
    uint v17519, uint v17520, float v17521, float v17522, uint v17523, uint v17524, float v17525,
    uint v17526, uint v17527, uint v17528, uint v17529, uint v17530, uint v17531, uint v17532,
    uint v17533, uint v17534, uint v17535, float v17536, uint v17537, uint v17538, uint v17539,
    uint v17540, uint v17541, uint v17542, uint v17543, uint v17544, uint v17545, uint v17546,
    uint v17547, uint v17548, uint v17549, uint v17550, uint v17551, uint v17552, uint v17553,
    uint v17554, uint v17555, uint v17556, uint v17557, uint v17558, uint v17559, uint v17560,
    bool v17562, bool v17563, bool v17564, bool v17565, bool v17566)
{
    ShadeSecondLayerResult result;
    bool v17583 = select((!(0.0f < v848)), or(v17562, select(v646, v17565, true)), true);

    float v17622;
    uint v17623, v17624, v17625;
    if (v17583)
    {
        bool v17619 = select(v17562, false, and(v926, and(nearHit, (!v17563))));
        uint v17620 = select(v17619, 0x3f800000u, v17519);
        v17622 = v17516;
        v17623 = v17517;
        v17624 = v17518;
        v17625 = v17620;
    }
    else
    {
        float4 v17585 = constants0[33u];
        float4 v17588 = constants0[34u];
        float4 v17591 = constants0[179u];
        float v17596 = mad((-v824), v17585.y, (1.0f - v17588.y));
        Texture2D<float4> v17600 = ResourceDescriptorHeap[min((v639 & 0x07ffffffu), 0x0009423eu)];
        float4 v17601 = v17600.SampleLevel(filter0, float2(mad(v17585.x, v815, v17588.x), v17596), 0.0f);
        precise float v17604 = rcp(v17591.x) * 2.0f;
        uint v17605 = asuint(v17604);
        uint v17606 = 0x7fffffffu & v17605;
        uint v17608 = select(isinf(v17604), v17606, v17605);
        float v17610 = v17591.x + (v811 - v17601.x);
        uint v17614 = asuint(saturate((asfloat(v17608) * v17610)));
        v17622 = v17610;
        v17623 = v17608;
        v17624 = v17606;
        v17625 = v17614;
    }
    bool v17627 = and(nearHit, (!v17563));
    bool v17629 = select(v17562, false, and(v926, v17627));
    bool v17632 = 0.0f < v798;
    precise float v17635 = v641 - v634;
    uint v17636 = select(v17629, 0x3f800000u, v17523);
    bool v17637 = 0.0f < v848;
    float v17640 = select(v17629, (v288 - v179.x), asfloat(v17623));
    float v17642 = select(v17629, (v289 - v179.y), v17622);
    uint v17644 = select(v17629, 0x3f800000u, v17524);
    float v17645 = select(v17629, 1.0f, v848);
    float v17646 = select(or(v17632, (0.0f > v798)), inv798, 0.0f);
    precise float v17648 = v17635 * v17646;
    float v17650 = select(v17629, max(0.0001f, v17648), asfloat(v17624));
    uint v17651 = asuint(v17650);
    uint v17652 = select(v17629, 0u, v17526);
    float v17653 = select(v17629, 0.0f, v17525);

    float v21222;
    uint v21223, v21224, v21225;
    float v21226, v21227;
    uint v21228;
    float v21229;
    uint v21230, v21231;
    float v21232;
    uint v21233, v21234, v21235, v21236, v21237, v21238;
    uint v21239, v21240, v21241, v21242;
    float v21243;
    uint v21244, v21245, v21246, v21247, v21248, v21249;
    uint v21250, v21251, v21252, v21253, v21254, v21255;
    uint v21256, v21257, v21258, v21259, v21260;
    if ((probeFlags & 32u) == 0u)
    {
        uint v21220 = select(v17629, 0u, v631);
        v21222 = v634;
        v21223 = v17558;
        v21224 = v17559;
        v21225 = v17560;
        v21226 = v288;
        v21227 = v289;
        v21228 = v21220;
        v21229 = v17645;
        v21230 = v17636;
        v21231 = v17644;
        v21232 = v17653;
        v21233 = v17652;
        v21234 = v17527;
        v21235 = v17528;
        v21236 = v17529;
        v21237 = v17530;
        v21238 = v17531;
        v21239 = v17532;
        v21240 = v17533;
        v21241 = v17534;
        v21242 = v17535;
        v21243 = v17536;
        v21244 = v17537;
        v21245 = v17538;
        v21246 = v17539;
        v21247 = v17540;
        v21248 = v17541;
        v21249 = v17542;
        v21250 = v17543;
        v21251 = v17544;
        v21252 = v17545;
        v21253 = v17546;
        v21254 = v17547;
        v21255 = v17548;
        v21256 = v17549;
        v21257 = v17550;
        v21258 = v17551;
        v21259 = v17552;
        v21260 = v17553;
    }
    else
    {
        uint v17657 = select(v17629, 0u, v17644);
        uint v17659 = select(v17629, 0u, v17531);
        uint v17660 = select(v17629, 0u, v17530);
        float v17661 = mad(v290, v290, mad(v288, v288, (v289 * v289)));
        float v17662 = sqrt(v17661);
        float v17663 = select(v17629, v17662, select(v17629, 0.0f, v641));
        float4 v17664 = constants0[183u];
        float v17670 = saturate(mad(hitDistance, v17664.x, v17664.y));
        float v17673 = saturate(mad(v17662, v17664.z, v17664.w)) * v17670;
        float v17674 = select(v17629, v17673, v17645);
        uint v17675 = select(v17629, 0x3f800000u, v17636);
        bool v17676 = 0.0f == v17674;
        uint v17677 = select(v17629, 0x3f800000u, v17528);
        uint v17678 = select(v17629, 0x3f800000u, v17527);
        bool v17679 = and(v645, v644);
        bool v17682 = select(v926, or(and(v17637, v17679), v17564), true);
        bool v17684 = or(v17676, or(v17562, v17682));
        uint v17691 = uint(anyInProbe(wave, 80u, (!v17684)));

        float v20933, v20934;
        uint v20935, v20936;
        float v20937;
        uint v20938, v20939, v20940, v20941, v20942, v20943;
        uint v20944, v20945, v20946, v20947;
        float v20948;
        uint v20949, v20950, v20951, v20952, v20953, v20954;
        uint v20955, v20956, v20957, v20958, v20959, v20960;
        uint v20961, v20962, v20963, v20964, v20965;
        if (v17691 == 0u)
        {
            v20933 = v288;
            v20934 = v289;
            v20935 = v17675;
            v20936 = v17657;
            v20937 = v17653;
            v20938 = v17652;
            v20939 = v17678;
            v20940 = v17677;
            v20941 = v17529;
            v20942 = v17660;
            v20943 = v17659;
            v20944 = v17532;
            v20945 = v17533;
            v20946 = v17534;
            v20947 = v17535;
            v20948 = v17536;
            v20949 = v17537;
            v20950 = v17538;
            v20951 = v17539;
            v20952 = v17540;
            v20953 = v17541;
            v20954 = v17542;
            v20955 = v17543;
            v20956 = v17544;
            v20957 = v17545;
            v20958 = v17546;
            v20959 = v17547;
            v20960 = v17548;
            v20961 = v17549;
            v20962 = v17550;
            v20963 = v17551;
            v20964 = v17552;
            v20965 = v17553;
        }
        else
        {
            bool v17694 = select(v17679, false, v17627);
            bool v17696 = or(v17676, v17562);
            bool v17697 = select(v17696, false, and(v926, v17694));

            float v17715, v17716;
            uint v17717, v17718;
            if (v17697)
            {
                uint v17712 = asuint(v290);
                uint v17713 = select(v17637, v17651, v904);
                v17715 = v288;
                v17716 = v289;
                v17717 = v17713;
                v17718 = v17712;
            }
            else
            {
                bool v17701 = select(v17696, false, and(v926, select(v17637, v17694, v17627)));
                uint v17702 = select(v17701, v904, v17652);
                float v17705 = select(v17701, mad(v17650, v798, v290), asfloat(v17533));
                uint v17706 = asuint(v17705);
                float v17708 = select(v17701, mad(v17650, v426, v289), v289);
                float v17710 = select(v17701, mad(v17650, v424, v288), v288);
                v17715 = v17710;
                v17716 = v17708;
                v17717 = v17702;
                v17718 = v17706;
            }
            bool v17721 = select(v17696, false, and(v926, select(v17637, v17694, v17627)));
            float v17727 = mad(v798, v798, mad(v424, v424, (v426 * v426)));
            float v17728 = select(v17721, v17727, asfloat(v17529));
            float v17729 = 4.0f * v17728;
            float v17731 = select(v17721, v17729, asfloat(v17532));
            uint4 v17732 = roots[2u];
            uint v17735 = (v17732.y >> 24u) & 12u;
            float2 v17737 = asfloat(probeData.Load2((600u + v17735)));
            float4 v17740 = constants0[62u];
            float4 v17743 = constants0[145u];
            bool v17746 = 0.0f == v17728;
            float v17747 = v17642 - v17737.y;
            float v17748 = v17640 - v17737.x;
            float v17749 = asfloat(v17678);
            precise float v17750 = v17743.z + v634;
            float v17754 = select(v17721, (v17740.x + v17743.z), asfloat(v17659));
            float v17760 = mad(v17750, v17750, mad(v17748, v17748, (v17747 * v17747)));
            float v17761 = mad(v17750, v798, mad(v17748, v424, (v17747 * v426)));
            float v17762 = v17761 * 2.0f;
            float v17763 = select(v17721, v17762, v17653);
            float v17766 = mad((-v17754), v17754, v17760);
            float v17767 = select(v17721, v17766, asfloat(v17660));
            float v17772 = select(v17721, mad(v17762, v17762, (-(v17729 * v17766))), asfloat(v17677));
            float v17774 = select(v17721, ((sqrt(v17760) - v17743.z) - v17740.x), v17749);
            float v17777 = saturate((v17774 * v17740.z));
            float v17778 = select(v17721, v17777, v17749);
            bool v17780 = select(or((0.0f > v17772), v17746), false, v17721);
            float v17781 = sqrt(v17772);
            float v17785 = rcp((v17728 + v17728));
            float v17786 = select(v17780, v17785, v17772);
            float v17788 = (-v17763) - v17781;
            float v17789 = v17781 - v17763;
            precise float v17790 = v17788 * v17785;
            float v17792 = select((v17788 == 0.0f), 0.0f, v17790);
            float v17793 = select(v17780, v17792, asfloat(select(v17721, 0xbf800000u, v17657)));
            precise float v17794 = v17789 * v17785;
            float v17796 = select((v17789 == 0.0f), 0.0f, v17794);
            float v17797 = select(v17780, v17796, asfloat(select(v17721, 0xbf800000u, v17675)));

            uint v17817, v17818;
            if (and((0.0f >= v17777), v17721))
            {
                uint v17813 = asuint(max(v17793, v17797));
                uint v17815 = asuint((v17743.w + v17743.w));
                v17817 = v17813;
                v17818 = v17815;
            }
            else
            {
                float v17801 = min(v17793, v17797);
                uint v17803 = asuint(select(v17721, v17801, v17797));
                float v17805 = select(v17721, (v17743.w + v17743.w), v17793);
                uint v17806 = asuint(v17805);
                uint v17809 = select(v17721, select((0.0f > v17801), v17806, v17803), v17806);
                uint v17810 = select(v17721, 0u, v17803);
                v17817 = v17810;
                v17818 = v17809;
            }
            bool v17819 = 0.0f < v17778;
            float v17821 = asfloat(v17717);
            float v17823 = select(v17721, min(asfloat(v17818), v17821), v17763);
            uint v17825 = select(v17721, 0u, v17818);
            uint v17826 = select(v17721, 0x3f800000u, v17817);
            float v17828 = select(v17721, select(v17819, v17823, 0.0f), v17763);
            float v17830 = min(asfloat(select(v17819, v17717, v17817)), v17821);
            float v17831 = select(v17721, v17830, v17821);
            bool v17832 = v17828 < v17831;
            bool v17833 = select(v17832, v17684, true);
            if (!anyInProbe(wave, 84u, (!v17833)))
            {
                uint v20920 = asuint(v17728);
                uint v20921 = asuint(v17731);
                uint v20926 = asuint(v17831);
                uint v20927 = select(v17721, 0u, asuint(v17767));
                uint v20928 = select(v17721, 0x3f800000u, asuint(v17778));
                uint v20929 = select(v17721, 0x3f800000u, asuint(v17786));
                uint v20930 = select(v17721, 0u, asuint(v17754));
                v20933 = v17715;
                v20934 = v17716;
                v20935 = v17826;
                v20936 = v17825;
                v20937 = v17828;
                v20938 = v20926;
                v20939 = v20928;
                v20940 = v20929;
                v20941 = v20920;
                v20942 = v20927;
                v20943 = v20930;
                v20944 = v20921;
                v20945 = v17718;
                v20946 = v17534;
                v20947 = v17535;
                v20948 = v17536;
                v20949 = v17537;
                v20950 = v17538;
                v20951 = v17539;
                v20952 = v17540;
                v20953 = v17541;
                v20954 = v17542;
                v20955 = v17543;
                v20956 = v17544;
                v20957 = v17545;
                v20958 = v17546;
                v20959 = v17547;
                v20960 = v17548;
                v20961 = v17549;
                v20962 = v17550;
                v20963 = v17551;
                v20964 = v17552;
                v20965 = v17553;
            }
            else
            {
                ApplySecondVolumesResult applySecondVolumesResult = applySecondVolumes(
                    wave, v179, v424, v426, exposure, v769, recordDescriptor, useRecordBias, lightRecords, v798, v905, v17534,
                    v17535, v17536, v17537, v17538, v17539, v17540, v17541, v17542, v17543, v17544, v17545,
                    v17546, v17547, v17548, v17549, v17550, v17551, v17552, v17553, v17554, v17555, v17556,
                    v17557, v17674, v17715, v17716, v17718, v17721, v17728, v17731, v17732, v17735, v17737,
                    v17740, v17743, v17746, v17754, v17767, v17778, v17785, v17786, v17825, v17826, v17828,
                    v17831, v17832, v17833);
                v20933 = applySecondVolumesResult.v20933;
                v20934 = applySecondVolumesResult.v20934;
                v20935 = applySecondVolumesResult.v20935;
                v20936 = applySecondVolumesResult.v20936;
                v20937 = applySecondVolumesResult.v20937;
                v20938 = applySecondVolumesResult.v20938;
                v20939 = applySecondVolumesResult.v20939;
                v20940 = applySecondVolumesResult.v20940;
                v20941 = applySecondVolumesResult.v20941;
                v20942 = applySecondVolumesResult.v20942;
                v20943 = applySecondVolumesResult.v20943;
                v20944 = applySecondVolumesResult.v20944;
                v20945 = applySecondVolumesResult.v20945;
                v20946 = applySecondVolumesResult.v20946;
                v20947 = applySecondVolumesResult.v20947;
                v20948 = applySecondVolumesResult.v20948;
                v20949 = applySecondVolumesResult.v20949;
                v20950 = applySecondVolumesResult.v20950;
                v20951 = applySecondVolumesResult.v20951;
                v20952 = applySecondVolumesResult.v20952;
                v20953 = applySecondVolumesResult.v20953;
                v20954 = applySecondVolumesResult.v20954;
                v20955 = applySecondVolumesResult.v20955;
                v20956 = applySecondVolumesResult.v20956;
                v20957 = applySecondVolumesResult.v20957;
                v20958 = applySecondVolumesResult.v20958;
                v20959 = applySecondVolumesResult.v20959;
                v20960 = applySecondVolumesResult.v20960;
                v20961 = applySecondVolumesResult.v20961;
                v20962 = applySecondVolumesResult.v20962;
                v20963 = applySecondVolumesResult.v20963;
                v20964 = applySecondVolumesResult.v20964;
                v20965 = applySecondVolumesResult.v20965;
            }
        }
        bool v20966 = select(nearHit, v17566, true);

        float v20985, v20986;
        uint v20987, v20988, v20989;
        if (v20966)
        {
            v20985 = v20933;
            v20986 = v20934;
            v20987 = v20935;
            v20988 = v20939;
            v20989 = v20940;
        }
        else
        {
            float4 v20968 = constants0[161u];
            float v20972 = saturate(mad(hitDistance, v20968.x, v20968.y));
            float v20973 = max(0.05f, v20972);
            uint v20976 = asuint((v20973 * asfloat(v20940)));
            uint v20979 = asuint((v20973 * asfloat(v20939)));
            uint v20982 = asuint((v20973 * asfloat(v20935)));
            v20985 = v20972;
            v20986 = v20973;
            v20987 = v20982;
            v20988 = v20979;
            v20989 = v20976;
        }
        float4 v20990 = constants0[135u];

        float v21169, v21170;
        uint v21171;
        float v21172, v21173, v21174, v21175, v21176;
        uint v21177, v21178;
        float v21179;
        uint v21180, v21181, v21182, v21183, v21184, v21185;
        uint v21186;
        if (and((v17663 >= abs(v20990.x)), v17629))
        {
            v21169 = v634;
            v21170 = v811;
            v21171 = v17559;
            v21172 = v824;
            v21173 = v20985;
            v21174 = v20986;
            v21175 = v17663;
            v21176 = v17674;
            v21177 = v20987;
            v21178 = v20936;
            v21179 = v20937;
            v21180 = v20988;
            v21181 = v20989;
            v21182 = v20942;
            v21183 = v20943;
            v21184 = v20944;
            v21185 = v20945;
            v21186 = v20946;
        }
        else
        {
            float v20996 = abs(v424);
            float v20997 = abs(v426);
            float v20998 = abs(v798);
            bool v21001 = and((v20998 >= v20996), (v20998 >= v20997));
            bool v21002 = v20997 >= v20996;
            float v21004 = select(v21001, v798, select(v21002, v426, v424));
            bool v21006 = v798 < 0.0f;
            bool v21007 = v424 < 0.0f;
            float v21010 = select(v21002, v424, select(v21007, v798, v816));
            float v21011 = select(v21001, select(v21006, v805, v424), v21010);
            bool v21012 = v426 < 0.0f;
            float v21013 = -v426;
            float v21015 = select(v21002, select(v21012, v816, v798), v21013);
            float v21018 = rcp(abs((v21004 * 2.0f)));
            float v21022 = select(v21002, select(v21012, 3.0f, 2.0f), select(v21007, 1.0f, 0.0f));
            float v21023 = select(v21001, select(v21006, 5.0f, 4.0f), v21022);
            float v21024 = select(v17629, v21023, v20986);
            precise float v21025 = v21011 * v21018;
            float v21027 = select(v17629, (v21025 + 1.5f), v17663);
            precise float v21028 = select(v21001, v21013, v21015) * v21018;
            float v21030 = select(v17629, (v21028 + 1.5f), v20985);
            float v21031 = mad(v21027, 2.0f, -3.0f);
            float v21032 = mad(v21030, 2.0f, -3.0f);
            float v21033 = -v21031;
            float v21034 = -v21032;
            uint v21035 = uint(v21024);
            bool v21036 = v21035 == 1u;
            bool v21038 = v21035 == 2u;
            bool v21039 = v21035 == 3u;
            bool v21041 = v21035 == 4u;
            float v21043 = select(or(v21041, or(v21039, v21038)), v21031, select(v21036, -1.0f, 1.0f));
            bool v21044 = v21035 == 5u;
            float v21045 = select(v21044, v21033, v21043);
            float v21047 = select(v21039, -1.0f, select(v21038, 1.0f, v21034));
            float v21049 = select(v21038, v21032, select(v21036, v21031, v21033));
            float v21051 = select(v21041, 1.0f, select(v21039, v21034, v21049));
            float v21052 = select(v21044, -1.0f, v21051);
            float4 v21053 = cube26.SampleLevel(filter2, float3(v21045, v21047, v21052), 0.0f);
            uint4 v21057 = roots[2u];
            float2 v21062 = asfloat(probeData.Load2((600u + ((v21057.y >> 24u) & 12u))));
            float4 v21065 = constants0[145u];
            float4 v21067 = constants0[62u];
            float v21070 = v17642 - v21062.y;
            float v21071 = v824 - v21062.y;
            float v21072 = v17640 - v21062.x;
            float v21073 = select(v17629, v21072, v20937);
            float v21074 = v815 - v21062.x;
            precise float v21077 = v21065.z + v634;
            float v21078 = v21065.z + v811;
            float v21081 = mad(v21077, v21077, mad(v21072, v21072, (v21070 * v21070)));
            float v21082 = select(v17629, v21081, v17674);
            float v21083 = mad(v21078, v21078, mad(v21074, v21074, (v21071 * v21071)));
            float v21084 = select(v17629, v21083, v824);
            float v21096 = ((sqrt(v21081) - v21065.z) - v21067.x) * v21067.z;
            float v21099 = ((sqrt(v21083) - v21065.z) - v21067.x) * v21067.z;
            bool v21102 = 0.0f < select(v17629, saturate(v21096), v634);
            bool v21103 = 0.0f < select(v17629, saturate(v21099), v811);
            float v21105 = select(v17629, (exposure * v21053.x), v634);
            float v21107 = select(v17629, (exposure * v21053.y), v811);
            float v21109 = select(v17629, (exposure * v21053.z), v815);
            bool v21112 = select(v21103, or(v21102, v17566), select(v21102, v17566, true));

            float v21148, v21149, v21150, v21151, v21152;
            uint v21153, v21154;
            float v21155;
            uint v21156, v21157, v21158, v21159;
            if (v21112)
            {
                v21148 = v21084;
                v21149 = v21030;
                v21150 = v21024;
                v21151 = v21027;
                v21152 = v21082;
                v21153 = v20987;
                v21154 = v20936;
                v21155 = v21073;
                v21156 = v20988;
                v21157 = v20989;
                v21158 = v20942;
                v21159 = v20943;
            }
            else
            {
                float4 v21114 = cube27.SampleLevel(filter2, float3(v21045, v21047, v21052), 0.0f);
                float v21118 = asfloat(v20943);
                float v21119 = mad(v21114.x, v21118, v21105);
                float v21121 = asfloat(v20989);
                float v21124 = asfloat(v20942);
                float v21125 = mad(v21114.y, v21124, v21107);
                float v21127 = asfloat(v20988);
                float v21130 = asfloat(v20936);
                float v21131 = mad(v21114.z, v21130, v21109);
                float v21133 = asfloat(v20987);
                uint v21137 = asuint((v21114.x * v21121));
                uint v21139 = asuint((v21114.y * v21127));
                bool v21140 = and(v21102, v17629);
                uint v21141 = select(v21140, asuint(v21119), asuint(mad(v21105, v21121, v21118)));
                uint v21142 = select(v21140, asuint(v21125), asuint(mad(v21107, v21127, v21124)));
                uint v21143 = select(v21140, asuint(v21131), asuint(mad(v21109, v21133, v21130)));
                uint v21145 = asuint((v21114.z * v21133));
                v21148 = v21114.x;
                v21149 = v21114.y;
                v21150 = v21114.z;
                v21151 = v21119;
                v21152 = v21125;
                v21153 = v21145;
                v21154 = v21143;
                v21155 = v21131;
                v21156 = v21139;
                v21157 = v21137;
                v21158 = v21142;
                v21159 = v21141;
            }
            uint v21163 = select(v17629, asuint(v21053.x), v20944);
            uint v21164 = select(v17629, asuint(v21053.y), v20945);
            uint v21165 = select(v17629, asuint(v21053.z), v20946);
            uint v21166 = asuint(v21109);
            v21169 = v21105;
            v21170 = v21107;
            v21171 = v21166;
            v21172 = v21148;
            v21173 = v21149;
            v21174 = v21150;
            v21175 = v21151;
            v21176 = v21152;
            v21177 = v21153;
            v21178 = v21154;
            v21179 = v21155;
            v21180 = v21156;
            v21181 = v21157;
            v21182 = v21158;
            v21183 = v21159;
            v21184 = v21163;
            v21185 = v21164;
            v21186 = v21165;
        }
        float v21187 = asfloat(v21177);
        float v21188 = -1.0f + v21187;
        uint v21190 = asuint(select(v17629, v21188, v21172));
        float v21192 = -1.0f + asfloat(v21181);
        float v21193 = select(v17629, v21192, v21169);
        float v21195 = -1.0f + asfloat(v21180);
        uint v21197 = asuint(select(v17629, v21195, v21170));
        float v21198 = asfloat(v21178);
        float v21199 = asfloat(v17625);
        uint v21202 = asuint(select(v17629, (v21198 * v21199), v21175));
        float v21205 = select(v17629, (asfloat(v21183) * v21199), v21179);
        float v21209 = select(v17629, (asfloat(v21182) * v21199), asfloat(v20938));
        uint v21210 = asuint(v21209);
        float v21212 = select(v17629, mad(v21192, v21199, 1.0f), v21176);
        float v21214 = select(v17629, mad(v21195, v21199, 1.0f), v21198);
        uint v21215 = asuint(v21214);
        float v21217 = select(v17629, mad(v21188, v21199, 1.0f), v21187);
        uint v21218 = asuint(v21217);
        v21222 = v21193;
        v21223 = v21197;
        v21224 = v21171;
        v21225 = v21190;
        v21226 = v21173;
        v21227 = v21174;
        v21228 = v21202;
        v21229 = v21212;
        v21230 = v21218;
        v21231 = v21215;
        v21232 = v21205;
        v21233 = v21210;
        v21234 = v21180;
        v21235 = v21181;
        v21236 = v20941;
        v21237 = v21182;
        v21238 = v21183;
        v21239 = v21184;
        v21240 = v21185;
        v21241 = v21186;
        v21242 = v20947;
        v21243 = v20948;
        v21244 = v20949;
        v21245 = v20950;
        v21246 = v20951;
        v21247 = v20952;
        v21248 = v20953;
        v21249 = v20954;
        v21250 = v20955;
        v21251 = v20956;
        v21252 = v20957;
        v21253 = v20958;
        v21254 = v20959;
        v21255 = v20960;
        v21256 = v20961;
        v21257 = v20962;
        v21258 = v20963;
        v21259 = v20964;
        v21260 = v20965;
    }

    // Apply the remaining filtered light contributions.
    uint v21261 = select(v17629, 0u, v21225);
    uint v21262 = select(v17629, 0x3f800000u, v21224);
    bool v21264 = ((probeFlags >> 22u) & 1u) == 1u;
    float v21265 = select(v17629, 0.0f, v21226);
    uint v21266 = select(v17629, 0x3f800000u, v21223);
    float v21267 = select(v17629, 1.0f, v21222);
    float v21268 = select(v17629, 0.0f, v21227);
    bool v21269 = and(v645, v644);
    bool v21271 = or(v17562, select(v21269, v17565, true));
    bool v21273 = select(v21264, select(v17637, v17566, v21271), true);
    bool v21283 = select(v21269, false, v17627);
    bool v21284 = and(v926, v21283);
    bool v21285 = select(v17562, false, v21284);
    bool v21286 = and(v17637, v21285);
    bool v21287 = and(v21264, v21286);
    uint lightVotes21280 = votePair(wave, 116u, (!v21273), v21287);

    uint v23380;
    float v23381, v23382, v23383, v23384, v23385;
    uint v23386, v23387, v23388;
    float v23389, v23390, v23391;
    uint v23392, v23393, v23394, v23395, v23396, v23397;
    uint v23398, v23399, v23400, v23401, v23402, v23403;
    float v23404;
    uint v23405, v23406, v23407, v23408, v23409, v23410;
    uint v23411, v23412, v23413, v23414, v23415, v23416;
    uint v23417, v23418, v23419, v23420, v23421;
    if ((lightVotes21280 & 1u) == 0u)
    {
        uint v23378 = asuint(v17640);
        v23380 = v766;
        v23381 = v424;
        v23382 = v426;
        v23383 = v290;
        v23384 = hitDistance;
        v23385 = v21267;
        v23386 = v21266;
        v23387 = v21262;
        v23388 = v21261;
        v23389 = v21265;
        v23390 = v21268;
        v23391 = v17642;
        v23392 = v23378;
        v23393 = v17651;
        v23394 = v17625;
        v23395 = v21234;
        v23396 = v21235;
        v23397 = v21236;
        v23398 = v21237;
        v23399 = v21238;
        v23400 = v21239;
        v23401 = v21240;
        v23402 = v21241;
        v23403 = v21242;
        v23404 = v21243;
        v23405 = v21244;
        v23406 = v21245;
        v23407 = v21246;
        v23408 = v21247;
        v23409 = v21248;
        v23410 = v21249;
        v23411 = v21250;
        v23412 = v21251;
        v23413 = v21252;
        v23414 = v21253;
        v23415 = v21254;
        v23416 = v21255;
        v23417 = v21256;
        v23418 = v21257;
        v23419 = v21258;
        v23420 = v21259;
        v23421 = v21260;
    }
    else
    {
        float v21304;
        uint v21305;
        if (v21287)
        {
            float v21302 = max(0.0001f, (hitDistance - v17650));
            v21304 = v21302;
            v21305 = v17651;
        }
        else
        {
            bool v21291 = select(v17637, v17627, and(v645, and(v644, v17627)));
            bool v21294 = and(v21264, select(v17562, false, and(v926, v21291)));
            float v21298 = select(and(v21294, v17632), min(hitDistance, v17650), hitDistance);
            uint v21299 = select(v21294, 0u, asuint(v21267));
            v21304 = v21298;
            v21305 = v21299;
        }
        bool v21307 = and(v645, and(v644, v17627));
        bool v21310 = select(v17562, false, and(v926, select(v17637, v17627, v21307)));
        bool v21311 = and(v21264, v21310);
        float v21312 = asfloat(v21305);
        float v21314 = select(v21311, (v21312 * v798), v17650);
        float v21316 = select(v21311, mad(v21312, v424, v17640), v17640);
        float v21318 = select(v21311, mad(v21312, v426, v17642), v17642);
        uint4 v21319 = asuint(constants0[115u]);
        uint4 v21324 = asuint(constants0[116u]);
        uint v21328 = select(v21311, v21319.z, v902);
        uint v21329 = select(v21311, v21319.y, v903);
        uint v21330 = select(v21311, v21324.z, v21262);
        uint v21331 = select(v21311, v21324.y, v21266);
        uint v21332 = select(v21311, v21324.x, v21261);
        uint v21333 = select(v21311, v21319.x, v21305);

        uint v21496, v21497, v21498, v21499, v21500, v21501;
        float v21502, v21503;
        uint v21504, v21505, v21506, v21507, v21508, v21509;
        uint v21510, v21511, v21512, v21513;
        float v21514;
        uint v21515, v21516;
        if ((v21319.w & 8u) == 0u)
        {
            v21496 = v21328;
            v21497 = v21329;
            v21498 = v21333;
            v21499 = v21331;
            v21500 = v21330;
            v21501 = v21332;
            v21502 = v21265;
            v21503 = v21268;
            v21504 = v17625;
            v21505 = v21234;
            v21506 = v21235;
            v21507 = v21236;
            v21508 = v21237;
            v21509 = v21238;
            v21510 = v21239;
            v21511 = v21240;
            v21512 = v21241;
            v21513 = v21242;
            v21514 = v21243;
            v21515 = v21244;
            v21516 = v21245;
        }
        else
        {
            float4 v21337 = constants4[0u];
            float4 v21342 = constants4[1u];
            float v21348 = asfloat(v21328);
            float v21349 = v21316 - v21342.x;
            float v21353 = v21316 - v21337.x;
            float v21356 = asfloat(v21329);
            precise float v21359 = v21349 * rcp(v21342.z);
            float v21362 = select(v21311, select((v21349 == 0.0f), 0.0f, v21359), v21348);
            float v21366 = mad((-(v21318 - v21342.y)), rcp(v21342.w), 1.0f);
            float v21367 = select(v21311, v21366, v21356);
            precise float v21368 = v21353 * rcp(v21337.z);
            float v21371 = select(v21311, select((v21353 == 0.0f), 0.0f, v21368), v21265);
            float v21373 = mad((-(v21318 - v21337.y)), rcp(v21337.w), 1.0f);
            float v21374 = select(v21311, v21373, v21268);
            float4 v21375 = image30.SampleLevel(filter2, float2(v21362, v21367), 0.0f);
            float4 v21380 = image29.SampleLevel(filter2, float2(v21371, v21374), 0.0f);
            float4 v21393 = image31.SampleLevel(filter2, float2(v21362, v21367), 0.0f);
            uint v21402 = select(v21311, asuint(v21393.x), v21238);
            uint v21403 = select(v21311, asuint(v21393.y), v21239);
            uint v21404 = select(v21311, asuint(v21393.z), v21240);
            uint v21405 = select(v21311, asuint(v21393.w), v21241);
            float4 v21406 = image28.SampleLevel(filter2, float2(v21371, v21374), 0.0f);
            uint v21414 = select(v21311, asuint(v21406.x), v21242);
            float v21415 = select(v21311, v21406.y, v21243);
            uint v21416 = select(v21311, asuint(v21406.z), v21244);
            uint v21417 = select(v21311, asuint(v21406.w), v21245);
            float v21426 = abs((mad(-0.5f, v21342.z, v21316) - v21342.x));
            precise float v21427 = v21426 * rcp((v21342.z * 0.5f));
            float v21430 = saturate(select((v21426 == 0.0f), 0.0f, v21427));
            float v21431 = abs((mad(-0.5f, v21342.w, v21318) - v21342.y));
            precise float v21432 = v21431 * rcp((v21342.w * 0.5f));
            float v21435 = saturate(select((v21431 == 0.0f), 0.0f, v21432));
            float v21439 = saturate((5.0000005f * (-0.8f + max(v21430, v21435))));
            float v21442 = (v21439 * v21439) * mad(-2.0f, v21439, 3.0f);
            float v21443 = asfloat(select(v21311, asuint(v21380.x), v21234));
            float v21445 = asfloat(select(v21311, asuint(v21380.y), v21235));
            float v21447 = asfloat(select(v21311, asuint(v21380.z), v21236));
            float v21449 = asfloat(select(v21311, asuint(v21380.w), v21237));
            float v21453 = v21406.y - v21393.y;
            uint v21455 = asuint(select(v21311, v21453, v21445));
            float v21456 = v21406.z - v21393.z;
            uint v21458 = asuint(select(v21311, v21456, v21447));
            float v21459 = v21406.w - v21393.w;
            uint v21461 = asuint(select(v21311, v21459, v21449));
            float v21464 = mad(v21442, (v21449 - v21375.w), v21375.w);
            float v21466 = mad(v21442, (v21406.x - v21393.x), v21393.x);
            float v21467 = select(v21311, v21466, v21265);
            float v21468 = mad(v21442, v21453, v21393.y);
            float v21469 = select(v21311, v21468, v21268);
            float v21470 = mad(v21442, v21459, v21393.w);
            uint v21472 = asuint(select(v21311, v21470, asfloat(v17625)));
            float v21473 = mad(v21442, v21456, v21393.z);
            uint v21475 = asuint(select(v21311, v21473, v21443));
            float v21476 = mad(v21442, (v21443 - v21375.x), v21375.x) * v21464;
            uint v21478 = asuint(select(v21311, v21476, asfloat(v21333)));
            float v21479 = mad(v21442, (v21445 - v21375.y), v21375.y) * v21464;
            uint v21481 = asuint(select(v21311, v21479, v21356));
            float v21482 = mad(v21442, (v21447 - v21375.z), v21375.z) * v21464;
            uint v21484 = asuint(select(v21311, v21482, v21348));
            float v21486 = select(v21311, (v21466 * v21470), asfloat(v21332));
            uint v21487 = asuint(v21486);
            float v21489 = select(v21311, (v21468 * v21470), asfloat(v21331));
            uint v21490 = asuint(v21489);
            float v21492 = select(v21311, (v21473 * v21470), asfloat(v21330));
            uint v21493 = asuint(v21492);
            v21496 = v21484;
            v21497 = v21481;
            v21498 = v21478;
            v21499 = v21490;
            v21500 = v21493;
            v21501 = v21487;
            v21502 = v21467;
            v21503 = v21469;
            v21504 = v21472;
            v21505 = v21475;
            v21506 = v21455;
            v21507 = v21458;
            v21508 = v21461;
            v21509 = v21402;
            v21510 = v21403;
            v21511 = v21404;
            v21512 = v21405;
            v21513 = v21414;
            v21514 = v21415;
            v21515 = v21416;
            v21516 = v21417;
        }

        uint v21552, v21553, v21554, v21555, v21556, v21557;
        if ((v21319.w & 40u) != 40u)
        {
            v21552 = v21496;
            v21553 = v21497;
            v21554 = v21498;
            v21555 = v21499;
            v21556 = v21500;
            v21557 = v21501;
        }
        else
        {
            float v21521 = asfloat(v21498);
            float v21523 = select(v21311, (asfloat(v21319.x) * v21521), v21521);
            uint v21524 = asuint(v21523);
            float v21526 = asfloat(v21497);
            float v21528 = select(v21311, (asfloat(v21319.y) * v21526), v21526);
            uint v21529 = asuint(v21528);
            float v21531 = asfloat(v21496);
            float v21533 = select(v21311, (asfloat(v21319.z) * v21531), v21531);
            uint v21534 = asuint(v21533);
            float v21536 = asfloat(v21501);
            float v21538 = select(v21311, (asfloat(v21324.x) * v21536), v21536);
            uint v21539 = asuint(v21538);
            float v21541 = asfloat(v21499);
            float v21543 = select(v21311, (asfloat(v21324.y) * v21541), v21541);
            uint v21544 = asuint(v21543);
            float v21546 = asfloat(v21500);
            float v21548 = select(v21311, (asfloat(v21324.z) * v21546), v21546);
            uint v21549 = asuint(v21548);
            v21552 = v21534;
            v21553 = v21529;
            v21554 = v21524;
            v21555 = v21544;
            v21556 = v21549;
            v21557 = v21539;
        }

        uint v21616, v21617, v21618, v21619, v21620, v21621;
        float v21622, v21623;
        uint v21624, v21625, v21626, v21627;
        if ((v21319.w & 16u) == 0u)
        {
            v21616 = v21552;
            v21617 = v21553;
            v21618 = v21554;
            v21619 = v21555;
            v21620 = v21556;
            v21621 = v21557;
            v21622 = v21502;
            v21623 = v21503;
            v21624 = v21504;
            v21625 = v21505;
            v21626 = v21506;
            v21627 = v21507;
        }
        else
        {
            float4 v21561 = constants0[112u];
            float4 v21566 = constants0[113u];
            float v21570 = asfloat(v21554);
            float v21571 = v21561.x - v21570;
            float v21572 = select(v21311, v21571, v21502);
            float v21573 = asfloat(v21553);
            float v21574 = v21561.y - v21573;
            float v21575 = select(v21311, v21574, v21503);
            float v21576 = asfloat(v21552);
            float v21577 = v21561.z - v21576;
            uint v21580 = asuint(select(v21311, v21577, asfloat(v21504)));
            float v21581 = asfloat(v21557);
            float v21582 = v21566.x - v21581;
            uint v21585 = asuint(select(v21311, v21582, asfloat(v21505)));
            float v21586 = asfloat(v21555);
            float v21587 = v21566.y - v21586;
            uint v21590 = asuint(select(v21311, v21587, asfloat(v21506)));
            float v21591 = asfloat(v21556);
            float v21592 = v21566.z - v21591;
            uint v21595 = asuint(select(v21311, v21592, asfloat(v21507)));
            float v21597 = select(v21311, mad(v21561.w, v21571, v21570), v21570);
            uint v21598 = asuint(v21597);
            float v21600 = select(v21311, mad(v21561.w, v21574, v21573), v21573);
            uint v21601 = asuint(v21600);
            float v21603 = select(v21311, mad(v21561.w, v21577, v21576), v21576);
            uint v21604 = asuint(v21603);
            float v21606 = select(v21311, mad(v21561.w, v21582, v21581), v21581);
            uint v21607 = asuint(v21606);
            float v21609 = select(v21311, mad(v21561.w, v21587, v21586), v21586);
            uint v21610 = asuint(v21609);
            float v21612 = select(v21311, mad(v21561.w, v21592, v21591), v21591);
            uint v21613 = asuint(v21612);
            v21616 = v21604;
            v21617 = v21601;
            v21618 = v21598;
            v21619 = v21610;
            v21620 = v21613;
            v21621 = v21607;
            v21622 = v21572;
            v21623 = v21575;
            v21624 = v21580;
            v21625 = v21585;
            v21626 = v21590;
            v21627 = v21595;
        }
        float v21629 = select(v21311, (v179.x + v21316), v21622);
        float v21631 = select(v21311, (v179.y + v21318), v21623);
        float v21633 = select(v21311, (v21314 + v290), v21318);
        float v21634 = asfloat(v21621);
        float v21635 = asfloat(v21618);
        float v21637 = select(v21311, max(v21634, v21635), v21634);
        float v21638 = asfloat(v21619);
        float v21639 = asfloat(v21617);
        float v21641 = select(v21311, max(v21638, v21639), v21638);
        float v21642 = asfloat(v21620);
        float v21643 = asfloat(v21616);
        float v21645 = select(v21311, max(v21642, v21643), v21642);
        float v21649 = select(and(v645, and(v644, (!inactive))), -1.0f, 1.0f);
        float v21650 = select(v21311, v21649, v290);
        uint v21651 = select(v21311, 0u, v21624);

        uint v23231, v23232, v23233, v23234, v23235, v23236;
        uint v23237, v23238, v23239, v23240, v23241, v23242;
        float v23243;
        uint v23244, v23245, v23246, v23247, v23248, v23249;
        uint v23250, v23251, v23252, v23253, v23254, v23255;
        uint v23256, v23257, v23258, v23259, v23260;
        if ((lightVotes21280 & 2u) != 0u)
        {
            uint v23228 = select(v21311, 0u, asuint(v21316));
            uint v23229 = select(v21311, 0u, asuint(v21314));
            v23231 = v23228;
            v23232 = v23229;
            v23233 = v21651;
            v23234 = v21625;
            v23235 = v21626;
            v23236 = v21627;
            v23237 = v21508;
            v23238 = v21509;
            v23239 = v21510;
            v23240 = v21511;
            v23241 = v21512;
            v23242 = v21513;
            v23243 = v21514;
            v23244 = v21515;
            v23245 = v21516;
            v23246 = v21246;
            v23247 = v21247;
            v23248 = v21248;
            v23249 = v21249;
            v23250 = v21250;
            v23251 = v21251;
            v23252 = v21252;
            v23253 = v21253;
            v23254 = v21254;
            v23255 = v21255;
            v23256 = v21256;
            v23257 = v21257;
            v23258 = v21258;
            v23259 = v21259;
            v23260 = v21260;
        }
        else
        {
            uint4 v21660 = roots[2u];
            uint v21663 = (v21660.y >> 24u) & 12u;
            float3 v21665 = asfloat(probeData.Load3((1756u + v21663)));
            float3 v21670 = asfloat(probeData.Load3((1784u + v21663)));
            float v21675 = select(v21311, (v21629 - v21665.x), asfloat(v21651));
            uint v21676 = asuint(v21675);
            float v21679 = select(v21311, (v21631 - v21665.y), select(v21311, 0.0f, v21314));
            uint v21680 = asuint(v21679);
            float v21683 = select(v21311, (v21633 - v21665.z), select(v21311, 0.0f, v21316));
            uint v21684 = asuint(v21683);
            float v21685 = 0.03125f * v21670.x;
            float v21687 = select(v21311, v21685, asfloat(v21508));
            uint v21690 = select(v21311, (0x7fffffffu & v21680), v21626);
            float v21693 = asfloat(v21690);
            float v21696 = max(max(asfloat((0x7fffffffu & v21676)), v21693), asfloat((0x7fffffffu & v21684)));
            float v21701 = mad(v21633, v21633, mad(v21629, v21629, (v21631 * v21631)));
            float v21704 = select(v21311, sqrt(v21701), asfloat(v21509));
            uint v21705 = uint(log2((v21670.z * v21696)));
            uint v21706 = select(v21311, v21705, v21625);
            float v21711 = select(v21311, (v21685 * float((1u << (v21705 & 31u)))), v21693);
            bool v21713 = select((6u > v21706), v21273, true);

            uint v21749, v21750, v21751, v21752, v21753, v21754;
            if (v21713)
            {
                uint v21746 = asuint(v21711);
                uint v21747 = select(v21311, 0xffffffffu, v21627);
                v21749 = v21684;
                v21750 = v21680;
                v21751 = v21676;
                v21752 = v21706;
                v21753 = v21746;
                v21754 = v21747;
            }
            else
            {
                float v21715 = rcp(v21711);
                uint v21716 = asuint(v21715);
                precise float v21717 = v21675 * v21715;
                precise float v21720 = v21679 * v21715;
                precise float v21723 = v21683 * v21715;
                float v21726 = mad(select((v21675 == 0.0f), 0.0f, v21717), 0.5f, 0.5f);
                float v21727 = mad(select((v21679 == 0.0f), 0.0f, v21720), 0.5f, 0.5f);
                float v21728 = mad(select((v21683 == 0.0f), 0.0f, v21723), 0.5f, 0.5f);
                float v21732 = float(int(lightGridSize));
                uint v21733 = lightGridSize * v21706;
                uint v21739 = uint((v21732 * v21728));
                uint v21741 = (v21733 + uint((v21732 * v21726))) * lightGridSize;
                uint v21743 = (v21741 + uint((v21732 * v21727))) * lightGridSize;
                uint v21744 = v21743 + v21739;
                v21749 = v21739;
                v21750 = v21743;
                v21751 = v21741;
                v21752 = v21733;
                v21753 = v21716;
                v21754 = v21744;
            }
            bool v21755 = 0xffffffffu != v21754;
            uint v21756 = v21754 << 3u;
            uint v21758 = select(v21311, select(v21755, v21756, 0xffffffffu), v21752);
            bool v21759 = select(v21755, v21273, true);

            uint v21777, v21778, v21779, v21780;
            if (v21759)
            {
                uint v21772 = select(v21311, v21756, v21749);
                uint v21773 = select(v21311, 0u, v21753);
                uint v21774 = select(v21311, 0xffffffffu, v21750);
                uint v21775 = select(v21311, 0u, v21754);
                v21777 = v21772;
                v21778 = v21774;
                v21779 = v21773;
                v21780 = v21775;
            }
            else
            {
                float4 v21762 = values10[min(v21758, 0x07ffffffu)];
                uint v21764 = asuint(v21762.x);
                uint v21766 = 255u & v21764;
                uint v21767 = 0xffffff00u & v21764;
                uint v21770 = select(and((0u == (0xffffff7fu & v21764)), v21310), 0xffffffffu, 0u);
                v21777 = v21764;
                v21778 = v21770;
                v21779 = v21767;
                v21780 = v21766;
            }
            uint v21781 = select(v21311, 0u, v21777);
            bool v21782 = 0xffffffffu == v21778;
            uint v21783 = select(v21311, 0u, v21778);
            uint v21784 = select(v21311, 0u, v21751);
            uint v21792 = uint(anyInProbe(wave, 124u, (!or(v21782, v21273))));

            uint v23198, v23199, v23200, v23201, v23202, v23203;
            uint v23204, v23205, v23206;
            float v23207;
            uint v23208, v23209, v23210, v23211, v23212, v23213;
            uint v23214, v23215, v23216, v23217, v23218, v23219;
            uint v23220, v23221, v23222, v23223, v23224;
            if (v21792 == 0u)
            {
                uint v23195 = asuint(v21687);
                uint v23196 = asuint(v21704);
                v23198 = v21781;
                v23199 = v21783;
                v23200 = v21784;
                v23201 = v23195;
                v23202 = v23196;
                v23203 = v21510;
                v23204 = v21511;
                v23205 = v21512;
                v23206 = v21513;
                v23207 = v21514;
                v23208 = v21515;
                v23209 = v21516;
                v23210 = v21246;
                v23211 = v21247;
                v23212 = v21248;
                v23213 = v21249;
                v23214 = v21250;
                v23215 = v21251;
                v23216 = v21252;
                v23217 = v21253;
                v23218 = v21254;
                v23219 = v21255;
                v23220 = v21256;
                v23221 = v21257;
                v23222 = v21258;
                v23223 = v21259;
                v23224 = v21260;
            }
            else
            {
                ScanSecondLightListResult scanSecondLightListResult = scanSecondLightList(
                    wave, dispatchWords, v21246, v21247, v21248, v21249, v21250, v21251, v21252, v21253, v21254,
                    v21255, v21256, v21257, v21258, v21259, v21260, v21311, v21510, v21511, v21512, v21513,
                    v21514, v21515, v21516, v21629, v21631, v21633, v21687, v21704, v21758, v21779, v21780,
                    v21781, v21782, v21783, v21784);
                v23198 = scanSecondLightListResult.v23198;
                v23199 = scanSecondLightListResult.v23199;
                v23200 = scanSecondLightListResult.v23200;
                v23201 = scanSecondLightListResult.v23201;
                v23202 = scanSecondLightListResult.v23202;
                v23203 = scanSecondLightListResult.v23203;
                v23204 = scanSecondLightListResult.v23204;
                v23205 = scanSecondLightListResult.v23205;
                v23206 = scanSecondLightListResult.v23206;
                v23207 = scanSecondLightListResult.v23207;
                v23208 = scanSecondLightListResult.v23208;
                v23209 = scanSecondLightListResult.v23209;
                v23210 = scanSecondLightListResult.v23210;
                v23211 = scanSecondLightListResult.v23211;
                v23212 = scanSecondLightListResult.v23212;
                v23213 = scanSecondLightListResult.v23213;
                v23214 = scanSecondLightListResult.v23214;
                v23215 = scanSecondLightListResult.v23215;
                v23216 = scanSecondLightListResult.v23216;
                v23217 = scanSecondLightListResult.v23217;
                v23218 = scanSecondLightListResult.v23218;
                v23219 = scanSecondLightListResult.v23219;
                v23220 = scanSecondLightListResult.v23220;
                v23221 = scanSecondLightListResult.v23221;
                v23222 = scanSecondLightListResult.v23222;
                v23223 = scanSecondLightListResult.v23223;
                v23224 = scanSecondLightListResult.v23224;
            }
            v23231 = v23198;
            v23232 = v23199;
            v23233 = v23200;
            v23234 = v21758;
            v23235 = v21779;
            v23236 = v21780;
            v23237 = v23201;
            v23238 = v23202;
            v23239 = v23203;
            v23240 = v23204;
            v23241 = v23205;
            v23242 = v23206;
            v23243 = v23207;
            v23244 = v23208;
            v23245 = v23209;
            v23246 = v23210;
            v23247 = v23211;
            v23248 = v23212;
            v23249 = v23213;
            v23250 = v23214;
            v23251 = v23215;
            v23252 = v23216;
            v23253 = v23217;
            v23254 = v23218;
            v23255 = v23219;
            v23256 = v23220;
            v23257 = v23221;
            v23258 = v23222;
            v23259 = v23223;
            v23260 = v23224;
        }
        float v23262 = min(150.0f, v21304);
        float v23266 = rcp(v21641);
        float v23268 = select(v21311, v23266, asfloat(v23234));
        float v23270 = rcp(v21645);
        float v23272 = select(v21311, v23270, asfloat(v23235));
        float v23274 = (-1.442695f * v21645) * v23262;
        float v23275 = select(v21311, v23274, v21304);
        precise float v23276 = v21635 * rcp(v21637);
        float v23279 = exp2(((-1.442695f * v21637) * v23262));
        float v23280 = select(v21311, v23279, v21635);
        precise float v23281 = v21639 * v23266;
        float v23285 = select((v21635 == 0.0f), 0.0f, v23276) * asfloat(v23233);
        float v23286 = exp2(((-1.442695f * v21641) * v23262));
        float v23287 = select(v21311, v23286, v21641);
        precise float v23288 = v21643 * v23270;
        float v23292 = select((v21639 == 0.0f), 0.0f, v23281) * asfloat(v23232);
        float v23293 = select(v21311, v23292, v21639);
        float v23294 = exp2(v23274);
        float v23295 = select(v21311, v23294, v21645);
        precise float v23296 = 1.0f - v23279;
        float v23299 = select((v21643 == 0.0f), 0.0f, v23288) * asfloat(v23231);
        float v23300 = select(v21311, v23299, v21643);
        precise float v23301 = 1.0f - v23286;
        float v23304 = select(v21311, (v23285 * saturate(v23296)), v21631);
        precise float v23305 = 1.0f - v23294;
        float v23306 = saturate(v23305);
        float v23307 = select(v21311, v23306, v21633);
        float v23309 = select(v21311, (v23292 * saturate(v23301)), v21629);
        float v23311 = select(v21311, (v23299 * v23306), v21637);
        bool v23313 = select(v21264, or(v17637, v21271), true);

        uint v23343;
        float v23344, v23345, v23346, v23347;
        uint v23348, v23349;
        if (v23313)
        {
            uint v23340 = asuint(v23287);
            uint v23341 = asuint(v23295);
            v23343 = v766;
            v23344 = v23300;
            v23345 = v23293;
            v23346 = v23275;
            v23347 = v23280;
            v23348 = v23340;
            v23349 = v23341;
        }
        else
        {
            float v23316 = v836 * (-v21650);
            float v23319 = mad(-1.3225f, mad((-v23316), v23316, 1.0f), 1.0f);
            float v23322 = mad(1.15f, v23316, sqrt(v23319));
            float v23324 = mad(-1.15f, v798, (v23322 * v21650));
            bool v23327 = abs(select((0.0f <= v23319), v23324, 0.0f)) > 0.0f;
            uint v23328 = select(v23327, 0x3f800000u, 0u);
            float v23329 = select(v23327, 1.0f, 0.0f);
            precise float v23330 = v23329 * v23280;
            bool v23331 = v23329 == 0.0f;
            float v23332 = select(v23331, 0.0f, v23330);
            precise float v23333 = v23329 * v23287;
            uint v23335 = asuint(select(v23331, 0.0f, v23333));
            precise float v23336 = v23329 * v23295;
            uint v23338 = asuint(select(v23331, 0.0f, v23336));
            v23343 = v23328;
            v23344 = v23324;
            v23345 = v23319;
            v23346 = v23322;
            v23347 = v23332;
            v23348 = v23335;
            v23349 = v23338;
        }
        uint v23350 = asuint(v23268);
        uint v23351 = asuint(v23272);
        bool v23354 = and(v21264, select(v17562, false, and(v926, v21307)));
        if (v23354)
        {
            uint v23376 = asuint(v23311);
            v23380 = v23343;
            v23381 = v23344;
            v23382 = v23345;
            v23383 = v21650;
            v23384 = v23346;
            v23385 = v23347;
            v23386 = v23348;
            v23387 = v23349;
            v23388 = v23376;
            v23389 = v23309;
            v23390 = v23304;
            v23391 = v23307;
            v23392 = v23231;
            v23393 = v23232;
            v23394 = v23233;
            v23395 = v23350;
            v23396 = v23351;
            v23397 = v23236;
            v23398 = v23237;
            v23399 = v23238;
            v23400 = v23239;
            v23401 = v23240;
            v23402 = v23241;
            v23403 = v23242;
            v23404 = v23243;
            v23405 = v23244;
            v23406 = v23245;
            v23407 = v23246;
            v23408 = v23247;
            v23409 = v23248;
            v23410 = v23249;
            v23411 = v23250;
            v23412 = v23251;
            v23413 = v23252;
            v23414 = v23253;
            v23415 = v23254;
            v23416 = v23255;
            v23417 = v23256;
            v23418 = v23257;
            v23419 = v23258;
            v23420 = v23259;
            v23421 = v23260;
        }
        else
        {
            float v23359 = 1.0f - max(0.0001f, (v21650 * v836));
            float v23360 = v23359 * v23359;
            float v23361 = v23360 * v23360;
            float v23362 = select(v21311, v23361, v23344);
            float v23363 = v23361 * v23359;
            uint v23365 = asuint(select(v21311, v23363, asfloat(v23343)));
            float v23366 = mad(v23363, -0.98f, 0.98f);
            float v23367 = select(v21311, v23366, v21650);
            float v23369 = select(v21311, (v23366 * v23304), v23304);
            float v23371 = select(v21311, (v23366 * v23309), v23309);
            uint v23374 = asuint(select(v21311, (v23366 * v23311), v23311));
            v23380 = v23365;
            v23381 = v23362;
            v23382 = v23345;
            v23383 = v23367;
            v23384 = v23346;
            v23385 = v23347;
            v23386 = v23348;
            v23387 = v23349;
            v23388 = v23374;
            v23389 = v23371;
            v23390 = v23369;
            v23391 = v23307;
            v23392 = v23231;
            v23393 = v23232;
            v23394 = v23233;
            v23395 = v23350;
            v23396 = v23351;
            v23397 = v23236;
            v23398 = v23237;
            v23399 = v23238;
            v23400 = v23239;
            v23401 = v23240;
            v23402 = v23241;
            v23403 = v23242;
            v23404 = v23243;
            v23405 = v23244;
            v23406 = v23245;
            v23407 = v23246;
            v23408 = v23247;
            v23409 = v23248;
            v23410 = v23249;
            v23411 = v23250;
            v23412 = v23251;
            v23413 = v23252;
            v23414 = v23253;
            v23415 = v23254;
            v23416 = v23255;
            v23417 = v23256;
            v23418 = v23257;
            v23419 = v23258;
            v23420 = v23259;
            v23421 = v23260;
        }
    }
    float v23424 = asfloat(v23386);
    float v23425 = asfloat(v21233);
    float v23427 = asfloat(v23387);
    float v23428 = asfloat(v21228);
    float v23429 = asfloat(v23388);
    float v23430 = mad(v23427, v23428, v23429);
    float v23431 = select(v17629, v23430, v23384);
    float v23432 = asfloat(v21230);
    float v23433 = mad(v23429, v23432, v23428);
    uint v23435 = asuint(select(v17629, v23433, v23428));
    float v23436 = mad(v23390, v21229, v21232);
    float v23437 = select(v17629, v23436, v21232);
    float v23438 = asfloat(v21231);
    float v23439 = mad(v23389, v23438, v23425);
    uint v23441 = asuint(select(v17629, v23439, v23425));
    float v23443 = v23432 * asfloat(v17520);
    uint v23445 = asuint(select(v17629, v23443, v23429));
    float v23446 = v23438 * v17521;
    uint v23448 = asuint(select(v17629, v23446, v835));
    bool v23451 = and(v645, and(v644, (!inactive)));
    float v23453 = select(v23451, mad(v23385, v21232, v23390), v23436);
    float v23454 = select(v23451, mad(v23424, v23425, v23389), v23439);
    float v23455 = v21229 * v17522;
    float v23456 = select(v17629, v23455, v23383);
    float v23457 = mad(v23443, v23427, select(v23451, v23430, v23433));
    float v23458 = select(v17629, v23457, v23382);
    float v23460 = mad(v23446, v23424, v23454);
    float v23461 = select(v17629, v23460, v23381);
    float v23462 = mad(v23455, v23385, v23453);
    uint v23464 = asuint(select(v17629, v23462, asfloat(v23380)));
    uint v23465 = select(v17629, asuint(v23457), v17520);
    float v23466 = select(v17629, v23460, v17521);
    float v23467 = select(v17629, v23462, v17522);
    result.v23470 = v23464;
    result.v23471 = v23461;
    result.v23472 = v23458;
    result.v23473 = v23456;
    result.v23474 = v23448;
    result.v23475 = v23431;
    result.v23476 = v23385;
    result.v23477 = v23386;
    result.v23478 = v23387;
    result.v23479 = v23445;
    result.v23480 = v23389;
    result.v23481 = v23390;
    result.v23482 = v23391;
    result.v23483 = v23392;
    result.v23484 = v23393;
    result.v23485 = v23435;
    result.v23486 = v23394;
    result.v23487 = v21229;
    result.v23488 = v23465;
    result.v23489 = v23466;
    result.v23490 = v23467;
    result.v23491 = v21230;
    result.v23492 = v21231;
    result.v23493 = v23437;
    result.v23494 = v23441;
    result.v23495 = v23395;
    result.v23496 = v23396;
    result.v23497 = v23397;
    result.v23498 = v23398;
    result.v23499 = v23399;
    result.v23500 = v23400;
    result.v23501 = v23401;
    result.v23502 = v23402;
    result.v23503 = v23403;
    result.v23504 = v23404;
    result.v23505 = v23405;
    result.v23506 = v23406;
    result.v23507 = v23407;
    result.v23508 = v23408;
    result.v23509 = v23409;
    result.v23510 = v23410;
    result.v23511 = v23411;
    result.v23512 = v23412;
    result.v23513 = v23413;
    result.v23514 = v23414;
    result.v23515 = v23415;
    result.v23516 = v23416;
    result.v23517 = v23417;
    result.v23518 = v23418;
    result.v23519 = v23419;
    result.v23520 = v23420;
    result.v23521 = v23421;
    return result;
}

struct ApplyFarVolumesResult
{
    float v27235;
    uint v27236;
    float v27237, v27238, v27239, v27240;
};

ApplyFarVolumesResult applyFarVolumes(
    uint wave, float4 v179, float exposure, uint recordDescriptor, bool useRecordBias, ByteAddressBuffer lightRecords,
    float v23548, float v23549, uint v23580, float v23581, uint v23582, uint v23583, uint v23584,
    uint v23585, uint v23586, uint v23587, uint v23588, uint v23589, uint v23590, uint v23591,
    uint v23592, uint v23593, uint v23594, uint v23595, uint v23596, uint v23597, uint v23598,
    float v23617, float4 v23619, float4 v23621, uint4 v23624, uint v23627, uint v24194, uint v24195,
    uint v24196, uint v24197, uint v24198, float v24236, float v24237, float v24268, float v24269,
    float v24271, bool v24276, bool v24277, float v24284, float v24287, float2 v24289, float v24310,
    bool v24317, float v24323, uint v24353, float v24354, float v24356, float v24359, float v24360,
    float v24361, float v24362, bool v24363, bool v24364)
{
    ApplyFarVolumesResult result;
    bool v24375 = and(v24363, v24277);
    float v24376 = v24269 - v179.y;
    float v24377 = select(v24375, v24376, v24354);
    float v24378 = v24268 - v179.x;
    float v24380 = select(v24375, v24378, asfloat(v24353));
    float v24381 = v24271 - v179.z;
    float v24382 = select(v24375, v24381, v24268);
    float v24383 = v23621.y + v23619.z;
    float v24384 = v24377 - v24289.y;
    float v24385 = v24378 - v24289.x;
    float v24386 = v23619.z + v24381;
    float v24392 = mad(v24386, v24386, mad(v24385, v24385, (v24384 * v24384)));
    float v24393 = mad(v24386, v23617, mad(v24385, v23548, (v24384 * v23549)));
    float v24394 = v24393 * 2.0f;
    float v24399 = mad(v24394, v24394, (-(v24287 * mad((-v24383), v24383, v24392))));
    float v24400 = select(v24375, v24399, v24360);
    bool v24403 = and(v24363, (!v24317));
    bool v24404 = select((0.0f > v24400), false, v24403);
    float v24405 = sqrt(v24400);
    float v24408 = select(v24404, v24323, v24400);
    float v24410 = (-v24394) - v24405;
    float v24411 = v24405 - v24394;
    precise float v24412 = v24410 * v24323;
    bool v24414 = v24408 == 0.0f;
    float v24416 = select(or((v24410 == 0.0f), v24414), 0.0f, v24412);
    float v24417 = select(v24404, v24416, select(v24375, -1.0f, v24361));
    precise float v24418 = v24411 * v24323;
    float v24421 = select(or((v24411 == 0.0f), v24414), 0.0f, v24418);
    float v24422 = select(v24404, v24421, select(v24375, -1.0f, v24269));
    float4 v24423 = constants2[2u];
    float v24429 = mad(0.001f, v24376, (-v24423.z));
    float v24434 = mad(0.001f, v24378, (-v24423.y));
    float v24436 = select(v24375, v24434, asfloat(v24194));
    float v24439 = v24423.x + mad(0.001f, v24381, (-v24423.w));
    float v24440 = select(v24375, v24439, asfloat(v24195));
    float v24443 = mad(v24439, v23617, mad(v24434, v23548, (v24429 * v23549)));
    float v24444 = v24443 * 2.0f;
    float v24445 = select(v24375, v24444, select(v24276, v24310, 0.0f));
    float v24446 = mad(v24439, v24439, mad(v24434, v24434, (v24429 * v24429)));
    float v24448 = mad((-v24423.x), v24423.x, v24446);
    float v24449 = select(v24375, v24448, v24271);
    float v24453 = select(v24375, mad(v24444, v24444, (-(v24287 * v24448))), v24287);
    bool v24455 = select((0.0f > v24453), false, v24403);
    float v24456 = sqrt(v24453);
    float v24459 = select(v24455, v24323, v24453);
    float v24461 = (-v24445) - v24456;
    float v24462 = v24456 - v24445;
    precise float v24463 = v24461 * v24323;
    float v24466 = select(v24455, select((v24461 == 0.0f), 0.0f, v24463), select(v24375, -1.0f, v24408));
    precise float v24467 = v24462 * v24323;
    float v24470 = select(v24455, select((v24462 == 0.0f), 0.0f, v24467), select(v24375, -1.0f, v24362));
    float v24472 = select(v24375, (1000.0f * v24466), v24466);
    float v24474 = select(v24375, (1000.0f * v24470), v24470);
    bool v24477 = and((0.0f < v24474), (0.0f < v24472));
    bool v24478 = select(v24477, v24364, true);

    float v24493;
    uint v24494;
    if (v24478)
    {
        uint v24491 = asuint(v24472);
        v24493 = v24474;
        v24494 = v24491;
    }
    else
    {
        float v24483 = asfloat(params4.Load((56u + ((v23624.y >> 6u) & 12u))));
        bool v24485 = v24483 < v24359;
        float v24488 = select(v24485, min(min(v24359, v24472), v24474), v24474);
        uint v24489 = select(v24485, 0u, 1u);
        v24493 = v24488;
        v24494 = v24489;
    }
    uint v24497 = select(select(v24477, false, v24375), 1u, v24494);
    float v24505 = select(or((0.0f < v24417), (0.0f < v24422)), min(v24359, max(v24417, v24422)), 0.0f);
    float v24506 = select(and((0u != v24497), v24375), v24505, v24493);
    float v24507 = rsqrt(v24284);
    float4 v24508 = constants0[73u];
    float4 v24512 = constants0[128u];
    float4 v24514 = constants2[11u];
    float4 v24518 = constants2[12u];
    float4 v24520 = constants2[14u];
    float v24524 = min(v24512.z, v24506);
    float v24525 = select(v24375, v24524, v24417);
    float v24526 = v24524 - v24356;
    float v24531 = v24526 * rcp(max(1.0f, round((0.005f * v24526))));
    float v24534 = min(max(1e-06f, v24531), max(0.01f, v24526));
    float v24535 = select(v24375, v24534, v24493);
    float v24537 = min(mad(0.5f, v24534, v24356), v24524);
    float v24538 = mad(v24537, v23549, v24377);
    float v24539 = select(v24375, v24538, v24440);
    float v24540 = mad(v24537, v23548, v24380);
    float v24542 = select(v24375, v24540, asfloat(v23588));
    float v24543 = mad(v24537, v23617, v24382);
    float v24545 = select(v24375, v24543, asfloat(v24497));
    float v24546 = v24538 - v24289.y;
    float v24547 = v24540 - v24289.x;
    float v24548 = v23619.z + v24543;
    precise float v24550 = v24507 * v23549;
    float v24553 = v24508.y * select((v23549 == 0.0f), 0.0f, v24550);
    precise float v24554 = v24507 * v23548;
    float v24558 = saturate((v24520.x * v24356));
    float v24559 = select(v24375, v24558, v24284);
    float v24560 = mad(v24548, v24548, mad(v24547, v24547, (v24546 * v24546)));
    precise float v24561 = v24507 * v23617;
    float v24564 = mad(v24508.x, select((v23548 == 0.0f), 0.0f, v24554), v24553);
    float v24566 = sqrt(v24560);
    float v24567 = mad(v24508.z, select((v23617 == 0.0f), 0.0f, v24561), v24564);
    float v24568 = v24514.w * (v24514.z - v24558);
    float v24572 = select(v24375, min(max(v24567, -1.0f), 1.0f), v24422);
    float v24573 = v24566 - v23619.z;
    float v24575 = select(v24375, v24573, asfloat(v23589));
    bool v24576 = v24514.z > v24559;
    float v24579 = v24514.z * v24558;
    precise float v24581 = v24579 * rcp((v24568 + v24558));
    float v24583 = select((v24579 == 0.0f), 0.0f, v24581);
    float v24584 = select(and(v24576, v24375), v24583, select(v24375, v24568, v24459));
    bool v24585 = select(v24576, false, v24375);
    float v24589 = 1.0f - v24514.z;
    float v24590 = select(v24585, v24589, v24449);
    float v24592 = (-1.0f + v24559) * v24589;
    float v24593 = select(v24585, v24592, v24284);
    float v24594 = mad(v24592, rcp(((1.000001f - v24559) - v24584)), 1.0f);
    float v24595 = select(v24585, v24594, v24584);
    precise float v24599 = log2(saturate((0.00025f * v24573))) * 0.5f;
    float v24604 = select(v24375, exp2(v24599), v24593);
    uint v24605 = v23624.y & 12u;
    float v24607 = asfloat(params1.Load((1756u + v24605)));
    float4 v24610 = image16.SampleLevel(filter2, float2(v24604, select(v24375, 0.375f, v24590)), 0.0f);
    float4 v24617 = image16.SampleLevel(filter2, float2(v24604, select(v24375, 0.125f, v24436)), 0.0f);
    float4 v24626 = image16.SampleLevel(filter2, float2(v24604, select(v24375, 0.625f, v24590)), 0.0f);
    float v24636 = v24514.y + -1.0f;
    float v24637 = select(v24375, v24636, v24593);
    float4 v24639 = constants0[72u];
    float v24642 = v24518.y - v24518.x;
    float v24643 = select(v24375, v24642, v24436);
    float v24644 = mad(v24642, saturate(mad(v24566, v24520.y, v24520.z)), v24518.x);
    float v24645 = v24644 * mad(v24636, saturate(v24595), 1.0f);
    float v24647 = select(v24375, v24645, asfloat(v23591));
    float v24650 = select(v24375, (v24610.z * v24645), asfloat(v24196));
    float v24653 = select(v24375, (v24610.y * v24645), asfloat(v24197));
    float v24654 = asfloat(select(v24375, asuint(v24610.x), v24198));
    float v24656 = select(v24375, (v24654 * v24645), v24654);
    float v24657 = select(v24375, 0.0f, v23581);
    float v24658 = asfloat(select(v24375, asuint(v24617.z), v23595));
    float v24661 = select(v24375, (v24658 * v24645), asfloat(v23583));
    float v24662 = asfloat(select(v24375, asuint(v24626.y), v23586));
    float v24664 = select(v24375, (v24662 * v24645), v24590);
    float v24666 = max(max(v24656, v24653), v24650);
    float v24668 = select(v24375, v24666, asfloat(v23592));
    float v24669 = asfloat(select(v24375, asuint(v24626.z), v23587));
    float v24671 = select(v24375, (v24669 * v24645), v24595);
    float v24672 = asfloat(select(v24375, asuint(v24626.x), v23585));
    float v24674 = select(v24375, (v24672 * v24645), v24445);
    float v24676 = select(v24375, (v24617.y * v24645), v24672);
    float v24677 = asfloat(select(v24375, asuint(v24617.x), v23593));
    float v24679 = select(v24375, (v24677 * v24645), v24662);
    float v24681 = select(v24375, (v24639.x * v24666), v24669);
    bool v24683 = select((v24607 > v24545), v24364, true);

    float v24744, v24745, v24746;
    uint v24747;
    float v24748;
    uint v24749, v24750, v24751, v24752;
    if (v24683)
    {
        uint v24738 = select(v24375, 0u, v23590);
        uint v24739 = select(v24375, 0x3f800000u, v23584);
        uint v24740 = select(v24375, 0u, v23582);
        uint v24741 = asuint(v24647);
        uint v24742 = select(v24375, 0u, v23580);
        v24744 = v24674;
        v24745 = v24671;
        v24746 = v24664;
        v24747 = v24742;
        v24748 = v24657;
        v24749 = v24740;
        v24750 = v24739;
        v24751 = v24738;
        v24752 = v24741;
    }
    else
    {
        float4 v24685 = constants0[33u];
        float4 v24688 = constants0[34u];
        float v24694 = mad((-v24685.y), v24539, (1.0f - v24688.y));
        float4 v24695 = image22.SampleLevel(filter0, float2(mad(v24685.x, v24542, v24688.x), v24694), 0.0f);
        float4 v24699 = constants0[167u];
        float4 v24701 = constants0[179u];
        float v24705 = v24695.x - v24545;
        precise float v24707 = v24705 * rcp((1e-07f + v24699.w));
        float v24710 = saturate(select((v24705 == 0.0f), 0.0f, v24707));
        float v24712 = v24710 * v24695.z;
        uint v24713 = asuint(v24712);
        uint v24714 = select((v24545 < (v24695.y - v24701.x)), 0u, 0x3f800000u);
        if (!(0.0f < v24712))
        {
            v24744 = v24674;
            v24745 = v24671;
            v24746 = v24664;
            v24747 = 0u;
            v24748 = 0.0f;
            v24749 = 0u;
            v24750 = v24714;
            v24751 = 0u;
            v24752 = v24713;
        }
        else
        {
            float4 v24717 = constants0[51u];
            float4 v24721 = constants0[57u];
            float v24725 = v24717.z * v24712;
            uint v24726 = asuint(v24725);
            float v24727 = v24717.y * v24712;
            float v24728 = v24717.x * v24712;
            uint v24729 = asuint(v24728);
            float v24730 = mad(v24721.z, v24712, v24671);
            float v24731 = mad(v24721.y, v24712, v24664);
            float v24732 = mad(v24721.x, v24712, v24674);
            uint v24735 = asuint(max(max(v24728, v24727), v24725));
            v24744 = v24732;
            v24745 = v24730;
            v24746 = v24731;
            v24747 = v24729;
            v24748 = v24727;
            v24749 = v24726;
            v24750 = v24714;
            v24751 = v24735;
            v24752 = v24713;
        }
    }
    float v24753 = rcp(v23621.x);
    float v24754 = asfloat(v24752);
    float v24755 = -v24575;
    precise float v24756 = v24755 * v24753;
    float v24759 = select((v24755 == 0.0f), 0.0f, v24756) + 1.0f;
    float v24760 = saturate(v24759);
    float4 v24761 = constants0[50u];
    float4 v24765 = constants0[132u];
    float4 v24768 = constants0[63u];
    float4 v24770 = constants0[66u];
    float4 v24774 = constants0[67u];
    float4 v24778 = constants0[56u];
    float v24785 = mad(mad(v24765.z, v24760, v24542), v24768.x, 0.5f);
    float v24787 = mad(mad(v24765.w, v24760, v24539), v24768.x, 0.5f);
    float v24788 = select(v24375, v24787, v24754);
    float v24791 = saturate(mad((-(v24575 - v24774.x)), v24774.y, 1.0f));
    float4 v24792 = image24.SampleLevel(filter6, float2(select(v24375, v24785, v24677), v24788), 0.0f);
    float v24797 = saturate(mad((-(v24575 - v24770.x)), v24770.y, 1.0f));
    float v24803 = mad(v24774.z, ((v24791 * v24791) * v24791), (v24770.z * ((v24797 * v24797) * v24797)));
    float v24805 = v24761.y * v24803;
    float v24806 = select(v24375, v24805, v24658);
    float v24807 = v24761.z * v24803;
    float v24809 = select(v24375, v24807, asfloat(v23596));
    float v24810 = asfloat(v24747);
    float v24812 = select(v24375, mad(v24761.x, v24803, v24810), v24810);
    float v24814 = select(v24375, mad(v24761.y, v24803, v24748), v24748);
    float v24815 = asfloat(v24749);
    float v24817 = select(v24375, mad(v24761.z, v24803, v24815), v24815);
    float v24819 = select(v24375, mad(v24778.x, v24803, v24744), v24744);
    float v24821 = max(max((v24761.x * v24803), v24805), v24807);
    float v24823 = select(v24375, mad(v24778.y, v24803, v24746), v24746);
    float v24825 = select(v24375, mad(v24778.z, v24803, v24745), v24745);
    float v24828 = select(v24375, (v24821 + asfloat(v24751)), v24677);
    float v24829 = select(v24375, v24792.x, v24754);
    bool v24832 = select((abs(v24829) > 0.0f), v24364, true);

    float v24854;
    uint v24855, v24856;
    if (v24832)
    {
        uint v24852 = select(v24375, 0u, select(v24375, asuint(v24617.y), v23594));
        v24854 = v24575;
        v24855 = v24751;
        v24856 = v24852;
    }
    else
    {
        float4 v24837 = constants0[131u];
        float4 v24839 = constants0[169u];
        float v24841 = -0.05f + v24837.w;
        uint v24842 = asuint(v24841);
        float v24843 = saturate(((v24575 - v23621.x) * v23621.z)) - v24841;
        float v24846 = saturate(mad(-20.0f, v24843, 1.0f)) * v24829;
        uint v24848 = asuint((v24839.w * v24846));
        v24854 = v24846;
        v24855 = v24842;
        v24856 = v24848;
    }
    float v24860 = v179.y + v24539;
    float v24861 = select(v24375, v24860, v24854);
    float v24862 = v179.x + v24542;
    float v24863 = select(v24375, v24862, v24542);
    float v24864 = v179.z + v24545;
    float v24866 = select(v24375, v24864, asfloat(v24855));
    uint v24867 = select(v24375, 0u, select(v24375, asuint(v24792.x), v24752));
    uint v24869 = select(useRecordBias, (recordDescriptor << 4u), 0u);
    float2 v24871 = asfloat(lightRecords.Load2((v24869 + 23072u)));
    float4 v24874 = constants0[52u];
    float4 v24878 = constants0[58u];
    float v24883 = select(v24375, (v24871.y * 0.5f), v24539);
    float v24884 = asfloat(v24856);
    float v24890 = select(v24375, mad(v24874.x, v24884, v24812), v24812);
    float v24891 = rcp(v24883);
    float v24894 = select(v24375, mad(v24874.y, v24884, v24814), v24814);
    float v24896 = select(v24375, mad(v24874.z, v24884, v24817), v24817);
    float v24897 = max((v24874.x * v24884), (v24874.y * v24884));
    float v24899 = select(v24375, max(v24897, (v24874.z * v24884)), asfloat(v23598));
    float v24901 = select(v24375, mad(v24878.x, v24884, v24819), v24819);
    float v24903 = select(v24375, mad(v24878.y, v24884, v24823), v24823);
    float v24905 = select(v24375, mad(v24878.z, v24884, v24825), v24825);
    float v24906 = v24828 + v24899;
    precise float v24907 = v24862 * v24891;
    precise float v24910 = v24860 * v24891;
    precise float v24913 = v24864 * v24891;
    float v24916 = v24906 + v24668;
    float v24917 = select(v24375, v24916, v24668);
    float v24919 = select(v24375, mad(v24639.y, v24906, v24681), v24681);
    float v24920 = mad(select((v24862 == 0.0f), 0.0f, v24907), 0.5f, 0.5f);
    float v24922 = select(v24375, saturate(v24920), v24806);
    uint v24923 = asuint(v24922);
    float v24924 = mad(select((v24860 == 0.0f), 0.0f, v24910), 0.5f, 0.5f);
    float v24926 = select(v24375, saturate(v24924), v24809);
    float v24927 = mad(select((v24864 == 0.0f), 0.0f, v24913), 0.5f, 0.5f);
    float v24929 = select(v24375, saturate(v24927), asfloat(v23597));
    uint v24930 = asuint(v24929);
    float v24931 = select(v24375, v24916, v24828);
    bool v24932 = 0.0f < v24922;
    bool v24933 = 0.0f < v24926;
    bool v24934 = 0.0f < v24929;
    bool v24937 = select(and(v24934, and(v24933, v24932)), v24364, true);
    bool v24949 = 1.0f > v24929;
    bool v24948 = 1.0f > v24926;
    bool v24947 = 1.0f > v24922;
    bool v24955 = and(v24948, v24947);
    bool v24956 = and(v24949, v24955);
    bool v24957 = select(v24956, v24937, true);
    bool v24958 = !v24957;
    uint bounds24944 = votePair(wave, 144u, (!v24937), v24958);

    float v25600, v25601, v25602, v25603, v25604, v25605;
    float v25606, v25607, v25608, v25609;
    uint v25610;
    float v25611, v25612;
    uint v25613, v25614;
    if ((bounds24944 & 1u) == 0u)
    {
        v25600 = v24901;
        v25601 = v24905;
        v25602 = v24903;
        v25603 = v24650;
        v25604 = v24653;
        v25605 = v24656;
        v25606 = v24890;
        v25607 = v24894;
        v25608 = v24896;
        v25609 = v24919;
        v25610 = v24867;
        v25611 = v24917;
        v25612 = v24931;
        v25613 = v24856;
        v25614 = v24923;
    }
    else
    {
        bool v24952 = and(v24934, and(v24933, and(v24932, v24375)));
        uint v24953 = select(v24952, 0u, v24867);
        float v24954 = select(v24952, v24917, v24931);
        if ((bounds24944 & 2u) == 0u)
        {
            v25600 = v24901;
            v25601 = v24905;
            v25602 = v24903;
            v25603 = v24650;
            v25604 = v24653;
            v25605 = v24656;
            v25606 = v24890;
            v25607 = v24894;
            v25608 = v24896;
            v25609 = v24919;
            v25610 = v24953;
            v25611 = v24917;
            v25612 = v24954;
            v25613 = v24856;
            v25614 = v24923;
        }
        else
        {
            // Test the two mask slices for this cell in increasing bit order.
            uint v24967 = asuint(v24899);
            bool inVolume24970 = and(v24949, and(v24948, and(v24947, v24952)));
            float v24974 = v24871.x + -1.0f;
            float v24981 = min(v24974, float(uint((v24871.x * v24922))));
            float v24982 = min(v24974, float(uint((v24871.x * v24926))));
            float v24983 = min(v24974, float(uint((v24871.x * v24929))));
            uint v24986 = select(inVolume24970, uint(v24981), v24856);
            uint v24988 = select(inVolume24970, uint(v24982), v24923);
            uint v24989 = uint((v24983 * 2.0f));
            uint v24990 = select(inVolume24970, 0u, v24953);
            float v24991 = select(inVolume24970, v24917, v24954);
            uint v24993 = 0u;
            float v24994 = v24901;
            float v24995 = v24905;
            float v24996 = v24903;
            float v24997 = v24650;
            float v24998 = v24653;
            float v24999 = v24656;
            float v25000 = v24890;
            float v25001 = v24894;
            float v25002 = v24896;
            float v25003 = v24919;
            uint v25004 = v24990;
            float v25005 = v24917;
            float v25006 = v24991;
            uint v25007 = v24967;

            float v25580, v25581, v25582, v25583, v25584, v25585;
            float v25586, v25587, v25588, v25589;
            uint v25590;
            float v25591, v25592;
            [loop] while (true)
            {
                uint v25009 = select(inVolume24970, (v24993 + v24989), v24930);
                uint4 v25010 = lightMasks.Load(int4(v24986, v24988, v25009, 0u));
                uint union25270 = combinedMask(wave, 152u, v24993, select(inVolume24970, v25010.x, 0u));

                uint v25593;
                if (union25270 == 0u)
                {
                    v25580 = v24994;
                    v25581 = v24995;
                    v25582 = v24996;
                    v25583 = v24997;
                    v25584 = v24998;
                    v25585 = v24999;
                    v25586 = v25000;
                    v25587 = v25001;
                    v25588 = v25002;
                    v25589 = v25003;
                    v25590 = v25004;
                    v25591 = v25005;
                    v25592 = v25006;
                    v25593 = v25007;
                }
                else
                {
                    uint v25273 = select(inVolume24970, union25270, v25007);
                    uint v25274 = v24993 << 5u;
                    uint v25276 = 0u;
                    float v25277 = v24994;
                    float v25278 = v24995;
                    float v25279 = v24996;
                    float v25280 = v24997;
                    float v25281 = v24998;
                    float v25282 = v24999;
                    float v25283 = v25000;
                    float v25284 = v25001;
                    float v25285 = v25002;
                    float v25286 = v25003;
                    uint v25287 = v25004;
                    float v25288 = v25005;
                    float v25289 = v25006;
                    uint v25290 = v25273;
                    uint remaining25275 = union25270;

                    float v25534, v25535, v25536, v25537, v25538, v25539;
                    uint v25540;
                    float v25553, v25555, v25557, v25560, v25563, v25565;
                    uint v25570;
                    [loop] while (true)
                    {
                        uint v25319 = uint(firstbitlow(remaining25275));
                        uint v25320 = v25319 + v25274;
                        uint v25322 = v25320 * 9u;
                        uint v25324 = select(inVolume24970, ((v25320 << 1u) | 1u), v25290);
                        float4 v25326 = lightTable[min(v25324, 0x07ffffffu)];
                        float v25327 = v25326.x;
                        float v25328 = v25326.y;
                        float v25329 = v25326.z;
                        uint v25348;
                        float3 localPosition = toVolumeSpace(lightRecords, v24869, v25322,
                            float3(v24863, v24861, v24866), v25348);
                        float v25443 = localPosition.y;
                        float v25449 = localPosition.z;
                        float v25454 = localPosition.x;
                        float v25473, v25474, v25475;

                        if (((v25348 >> 2u) & 1u) != 1u)
                        {
                            float v25468 = mad(v25454, v25454, mad(v25449, v25449, (v25443 * v25443)));
                            float v25471 = select((1.0f > sqrt(v25468)), 1.0f, 0.0f);
                            v25473 = v25471;
                            v25474 = v25471;
                            v25475 = v25471;
                        }
                        else
                        {
                            float v25458 = select((abs(v25454) < 1.0f), 1.0f, 0.0f);
                            float v25461 = select((abs(v25443) < 1.0f), 1.0f, 0.0f);
                            float v25464 = select((abs(v25449) < 1.0f), 1.0f, 0.0f);
                            v25473 = v25464;
                            v25474 = v25461;
                            v25475 = v25458;
                        }
                        uint v25477 = select(inVolume24970, asuint(v25327), v25290);
                        float v25482 = ((0.003921569f * v25475) * v25474) * v25473;
                        uint v25485 = min(((((v25322 + 1447u) << 4u) + v24869) | 12u), 0x7fffffc0u);
                        uint v25493 = (v25348 >> 8u) & 31u;
                        float v25495 = v25482 * float((lightRecords.Load(v25485) & 255u));
                        float v25497 = v25495 * v25329;
                        float v25498 = v25495 * v25328;
                        float v25499 = asfloat(v25477);
                        float v25500 = v25495 * v25499;
                        float v25501 = select(inVolume24970, v25500, v25499);

                        float v25541, v25542, v25543, v25544, v25545;
                        if ((v25348 & 3u) == 0u)
                        {
                            uint v25532 = asuint(v25501);
                            v25534 = v25280;
                            v25535 = v25281;
                            v25536 = v25282;
                            v25537 = v25283;
                            v25538 = v25284;
                            v25539 = v25285;
                            v25540 = v25532;
                            v25541 = v25498;
                            v25542 = v25497;
                            v25543 = 0.0f;
                            v25544 = 0.0f;
                            v25545 = 0.0f;
                        }
                        else
                        {
                            float v25503 = 1.0f - v25495;
                            precise float v25507 = 0.0f - v25289;
                            precise float v25508 = 0.0f - v25286;
                            float v25510 = select(inVolume24970, (v25503 * v25282), v25282);
                            float v25512 = select(inVolume24970, (v25503 * v25281), v25281);
                            float v25514 = select(inVolume24970, (v25503 * v25280), v25280);
                            precise float v25515 = 0.0f - v25288;
                            float v25516 = -v25495;
                            float v25518 = select(inVolume24970, mad(v25516, v25283, v25283), v25283);
                            float v25520 = select(inVolume24970, mad(v25516, v25284, v25284), v25284);
                            float v25522 = select(inVolume24970, mad(v25516, v25285, v25285), v25285);
                            float v25524 = select(inVolume24970, ((v25500 - v25277) * v25495), v25499);
                            uint v25525 = asuint(v25524);
                            float v25526 = (v25498 - v25279) * v25495;
                            float v25527 = (v25497 - v25278) * v25495;
                            float v25528 = v25507 * v25495;
                            float v25529 = v25508 * v25495;
                            float v25530 = v25515 * v25495;
                            v25534 = v25514;
                            v25535 = v25512;
                            v25536 = v25510;
                            v25537 = v25518;
                            v25538 = v25520;
                            v25539 = v25522;
                            v25540 = v25525;
                            v25541 = v25526;
                            v25542 = v25527;
                            v25543 = v25529;
                            v25544 = v25528;
                            v25545 = v25530;
                        }
                        uint v25547 = 1u << (v25319 & 31u);
                        float v25549 = asfloat(v25287);
                        v25553 = select(inVolume24970, (v25289 + v25544), v25289);
                        v25555 = select(inVolume24970, (v25286 + v25543), v25286);
                        v25557 = select(inVolume24970, (v25278 + v25542), v25278);
                        v25560 = select(inVolume24970, (v25279 + v25541), v25279);
                        v25563 = select(inVolume24970, (v25277 + asfloat(v25540)), v25277);
                        v25565 = select(inVolume24970, (v25545 + v25288), v25288);
                        float v25567 = mad((0.032258064f * (-1.0f + v25549)), float(v25493), (1.0f - v25549));
                        float v25569 = select(inVolume24970, mad(v25567, v25495, v25549), v25549);
                        v25570 = asuint(v25569);
                        uint v25571 = v25276 + 1u;
                        bool v25573 = or((remaining25275 == v25547), (v25571 >= 4096u));
                        if (v25573) break;
                        uint v25575 = v25547 ^ remaining25275;
                        uint v25576 = select(inVolume24970, v25575, v25540);
                        v25276 = v25571;
                        v25277 = v25563;
                        v25278 = v25557;
                        v25279 = v25560;
                        v25280 = v25534;
                        v25281 = v25535;
                        v25282 = v25536;
                        v25283 = v25537;
                        v25284 = v25538;
                        v25285 = v25539;
                        v25286 = v25555;
                        v25287 = v25570;
                        v25288 = v25565;
                        v25289 = v25553;
                        v25290 = v25576;
                        remaining25275 = v25575;
                    }
                    v25580 = v25563;
                    v25581 = v25557;
                    v25582 = v25560;
                    v25583 = v25534;
                    v25584 = v25535;
                    v25585 = v25536;
                    v25586 = v25537;
                    v25587 = v25538;
                    v25588 = v25539;
                    v25589 = v25555;
                    v25590 = v25570;
                    v25591 = v25565;
                    v25592 = v25553;
                    v25593 = v25540;
                }
                uint v25594 = v24993 + 1u;
                if (v25594 == 2u) break;
                v24993 = v25594;
                v24994 = v25580;
                v24995 = v25581;
                v24996 = v25582;
                v24997 = v25583;
                v24998 = v25584;
                v24999 = v25585;
                v25000 = v25586;
                v25001 = v25587;
                v25002 = v25588;
                v25003 = v25589;
                v25004 = v25590;
                v25005 = v25591;
                v25006 = v25592;
                v25007 = v25593;
            }
            v25600 = v25580;
            v25601 = v25581;
            v25602 = v25582;
            v25603 = v25583;
            v25604 = v25584;
            v25605 = v25585;
            v25606 = v25586;
            v25607 = v25587;
            v25608 = v25588;
            v25609 = v25589;
            v25610 = v25590;
            v25611 = v25591;
            v25612 = v25592;
            v25613 = v24986;
            v25614 = v24988;
        }
    }
    bool v25615 = 0.0f < v25611;
    float v25616 = rcp(v25611);
    precise float v25617 = v25616 * v25609;
    precise float v25621 = v25616 * v25612;
    float v25624 = select(v25615, select((v25609 == 0.0f), 0.0f, v25617), v25609);
    float v25625 = select(v24375, v25624, v25611);
    float v25626 = select(v25615, select((v25612 == 0.0f), 0.0f, v25621), 1.0f);
    float v25627 = select(v24375, v25626, v25609);
    float v25628 = select(v24375, 0.0f, v25612);
    float v25629 = select(v24375, 0.0f, asfloat(v25613));
    bool v25632 = select((0.0f == asfloat(v25610)), v24364, true);

    float v25859, v25860, v25861, v25862, v25863, v25864;
    float v25865, v25866, v25867, v25868;
    uint v25869;
    float v25870, v25871, v25872;
    uint v25873;
    if (v25632)
    {
        uint v25857 = select(v24375, 0u, v25614);
        v25859 = v24545;
        v25860 = v25603;
        v25861 = v25604;
        v25862 = v25605;
        v25863 = v24661;
        v25864 = v24676;
        v25865 = v24679;
        v25866 = v24863;
        v25867 = v24861;
        v25868 = v24866;
        v25869 = v25610;
        v25870 = v25625;
        v25871 = v25628;
        v25872 = v25629;
        v25873 = v25857;
    }
    else
    {
        float4 v25634 = constants1[33u];
        float4 v25639 = constants1[34u];
        float4 v25644 = constants1[35u];
        float v25655 = mad(v25634.z, v24866, mad(v25634.y, v24861, (v25634.x * v24863)));
        float v25656 = mad(v25639.z, v24866, mad(v25639.y, v24861, (v25639.x * v24863)));
        float v25657 = mad(v25644.z, v24866, mad(v25644.y, v24861, (v25644.x * v24863)));
        float v25658 = v25634.w + v25655;
        float v25659 = v25639.w + v25656;
        float v25660 = v25644.w + v25657;
        float v25661 = mad(v25658, 2.0f, -1.0f);
        float v25662 = mad(v25659, 2.0f, -1.0f);
        bool v25667 = or((abs(v25662) > 1.0f), (abs(v25661) > 1.0f));
        float v25668 = select(v25667, 0.0f, v25658);
        float v25669 = select(v25667, 1.0f, v25659);
        float v25670 = select(v25667, 0.0f, v25661);
        float v25671 = select(v25667, 0.0f, v25657);

        float v25689, v25690, v25691, v25692;
        if (v25667)
        {
            v25689 = v25669;
            v25690 = v25668;
            v25691 = v25670;
            v25692 = v25671;
        }
        else
        {
            float4 v25677 = image20.SampleLevel(filter2, float2(v25658, v25659), 1.0f);
            float v25678 = v25677.x;
            float v25679 = v25677.y;
            float v25680 = v25677.z;
            float v25683 = max(asfloat((0x7fffffffu & asuint(v25661))), asfloat((0x7fffffffu & asuint(v25662))));
            float v25686 = saturate((10.0f * (-0.9f + v25683)));
            v25689 = v25686;
            v25690 = v25678;
            v25691 = v25679;
            v25692 = v25680;
        }
        float3 v25703 = asfloat(probeData.Load3((1996u + v23627)));
        float v25707 = mad(v25703.z, v24863, v25703.x);
        float v25708 = mad(v25703.z, v24861, v25703.y);
        float4 v25709 = layers23.SampleLevel(filter2, float3(v25707, v25708, 0.0f), 0.0f);
        float4 v25713 = layers13.SampleLevel(filter2, float3(v25707, v25708, 0.0f), 0.0f);
        precise float v25717 = 0.25f * log2((0.000125f * v24545));
        float4 v25720 = ramp21.SampleLevel(filter2, exp2(v25717), 0.0f);
        float4 v25726 = constants0[134u];
        float4 v25728 = constants0[148u];
        float4 v25730 = constants0[68u];
        uint4 v25733 = asuint(constants1[3u]);
        float4 v25735 = constants0[162u];
        float4 v25737 = constants0[161u];
        float4 v25739 = constants0[69u];
        float v25744 = saturate((v25726.w * v24545));
        float v25745 = mad(v25728.z, max(max(v25606, v25607), v25608), -1.0f);
        float v25748 = saturate((v25745 * select(isinf(-2.0f), 2.0f, -2.0f)));
        float v25751 = v25748 * v25625;
        float v25752 = min(v25692, max(0.0f, mad(v25691, v25660, (-v25690))));
        float v25760 = mad((-(v24572 + v24572)), v25751, mad(v25751, v25751, 1.0f));
        float v25763 = asfloat(params1.Load((1224u + v24605)));
        float v25768 = asfloat(params2.Load((240u + ((v23624.y >> 2u) & 12u))));
        float v25771 = mad((-v25751), v25751, 1.0f);
        precise float v25773 = exp2((-1.442695f * v25752)) + v25730.y;
        float v25774 = saturate(v25773);
        precise float v25775 = 1.5f * log2(v25760);
        float v25778 = mad((v25730.z - v25774), v25689, v25774);
        precise float v25780 = v25771 * rcp(exp2(v25775));
        float v25783 = 0.07957747f * select((v25771 == 0.0f), 0.0f, v25780);
        float v25788 = asfloat(v24750);
        float v25789 = v25778 * v25788;
        float v25795 = exposure * (0.88622755f * (v25709.z - v25713.z));
        float v25797 = exposure * (0.88622755f * (v25709.y - v25713.y));
        float v25798 = exposure * (0.88622755f * (v25709.x - v25713.x));
        float v25802 = mad(v25795, v25744, (exposure * (0.88622755f * v25713.z)));
        float v25804 = mad(v25797, v25744, (exposure * (0.88622755f * v25713.y)));
        float v25805 = mad(v25798, v25744, (exposure * (0.88622755f * v25713.x)));
        float v25809 = saturate((1.3333334f * (-0.25f + v25778)));
        float v25810 = v25737.z * v25788;
        float v25817 = v24679 * v25809;
        float v25818 = v24676 * v25809;
        float v25819 = v24661 * v25809;
        float v25820 = v25768 * ((v25739.x * v25789) * v25720.x);
        float v25821 = (v25805 * v25627) * v25810;
        float v25822 = (v25804 * v25627) * v25810;
        float v25824 = (v25802 * v25627) * v25810;
        float v25829 = max(min(v25819, 0.0f), min(max(v25819, 0.0f), v25763));
        float v25831 = mad((v25768 * ((v25739.y * v25789) * v25720.y)), v25783, v25822);
        uint v25832 = asuint(v25831);
        float v25837 = max(min(v25818, 0.0f), min(max(v25818, 0.0f), v25763));
        float v25838 = mad((v25768 * ((v25739.z * v25789) * v25720.z)), v25783, v25824);
        float v25843 = max(min(v25817, 0.0f), min(max(v25817, 0.0f), v25763));
        float v25844 = mad(v25820, v25783, v25821);
        float v25845 = v25837 * v25788;
        float v25846 = select((v25733.w == 0u), v25627, 1.0f);
        float v25847 = mad(v25831, v25607, ((v25735.w * v25604) * v25822));
        float v25848 = v25843 * v25788;
        float v25849 = mad(v25844, v25606, ((v25735.w * v25605) * v25821));
        float v25850 = v25829 * v25788;
        float v25851 = mad(v25838, v25608, ((v25735.w * v25603) * v25824));
        float v25852 = mad(v25845, v25846, v25847);
        uint v25854 = asuint(mad(v25848, v25846, v25849));
        float v25855 = mad(v25850, v25846, v25851);
        v25859 = v25846;
        v25860 = v25848;
        v25861 = v25845;
        v25862 = v25850;
        v25863 = v25829;
        v25864 = v25837;
        v25865 = v25843;
        v25866 = v25844;
        v25867 = v25820;
        v25868 = v25838;
        v25869 = v25832;
        v25870 = v25821;
        v25871 = v25855;
        v25872 = v25852;
        v25873 = v25854;
    }
    float v25874 = -1.442695f * v24535;
    float v25882 = exp2((v25874 * v25600));
    float v25883 = select(v24375, v25882, v25600);
    float v25884 = exp2((v25874 * v25602));
    float v25885 = select(v24375, v25884, v25859);
    float v25886 = exp2((v25874 * v25601));
    float v25887 = select(v24375, v25886, v24535);
    float v25889 = rcp(max(1e-06f, v25602));
    float v25890 = select(v24375, v25889, v25862);
    precise float v25891 = 1.0f - v25884;
    precise float v25892 = 1.0f - v25886;
    float v25893 = rcp(max(1e-06f, v25601));
    float v25894 = select(v24375, v25893, v25606);
    precise float v25895 = 1.0f - v25882;
    float v25896 = v25892 * v25871;
    float v25897 = select(v24375, v25896, v25608);
    float v25898 = v25891 * v25872;
    float v25899 = select(v24375, v25898, v25607);
    float v25901 = select(v24375, (-200.0f + (v24359 - v24356)), v25861);
    float v25905 = select(v24375, (v25896 * v25893), v24359);
    float v25906 = (v25895 * asfloat(v25873)) * rcp(max(1e-06f, v25600));
    float v25907 = select(v24375, v25906, v25602);
    float v25909 = select(v24375, (v25898 * v25889), v25601);
    float v25911 = select(v24375, (200.0f + v24356), v25860);
    bool v25912 = 0.0f < v25901;
    bool v25913 = select(v25912, v24364, true);
    uint v25920 = uint(anyInProbe(wave, 156u, (!v25913)));

    float v27207, v27208, v27209, v27210, v27211, v27212;
    float v27213, v27214, v27215;
    if (v25920 == 0u)
    {
        v27207 = v24377;
        v27208 = v24380;
        v27209 = v24525;
        v27210 = v25887;
        v27211 = v25885;
        v27212 = v25883;
        v27213 = v25905;
        v27214 = v25909;
        v27215 = v25907;
    }
    else
    {
        bool v25923 = and(v25912, v24375);
        float v25926 = min(v25901, max(0.01f, (v24525 - v25911)));
        float v25929 = saturate((v24520.x * v25911));
        float v25930 = select(v25923, v25929, v25911);
        float v25931 = min(mad(0.5f, v25926, v25911), v24525);
        float v25932 = mad(v25931, v23549, v24377);
        float v25933 = select(v25923, v25932, v24377);
        float v25934 = mad(v25931, v23548, v24380);
        float v25935 = select(v25923, v25934, v24380);
        float v25936 = mad(v25931, v23617, v24382);
        float v25937 = select(v25923, v25936, v24382);
        float v25938 = v25932 - v24289.y;
        float v25939 = v25934 - v24289.x;
        float v25940 = v23619.z + v25936;
        float v25943 = mad(v25940, v25940, mad(v25939, v25939, (v25938 * v25938)));
        float v25944 = sqrt(v25943);
        float v25946 = v24514.w * (v24514.z - v25929);
        float v25947 = v25944 - v23619.z;
        float v25948 = select(v25923, v25947, v25866);
        bool v25949 = v24514.z > v25930;
        float v25952 = v24514.z * v25929;
        precise float v25954 = v25952 * rcp((v25946 + v25929));
        float v25957 = select(and(v25949, v25923), select((v25952 == 0.0f), 0.0f, v25954), v25930);
        bool v25958 = select(v25949, false, v25923);
        float v25963 = rcp(((1.000001f - v25957) - v25946));
        float v25964 = select(v25958, v25963, v25901);
        float v25966 = mad(((-1.0f + v25957) * v24589), v25963, 1.0f);
        float v25967 = select(v25958, v25966, v25957);
        precise float v25971 = log2(saturate((0.00025f * v25947))) * 0.5f;
        float v25976 = select(v25923, 0.0f, v25868);
        float v25977 = select(v25923, 1.0f, v25865);
        float v25978 = mad(v24643, saturate(mad(v25944, v24520.y, v24520.z)), v24518.x);
        float v25980 = select(v25923, exp2(v25971), v25899);
        float v25982 = select(v25923, 0.0f, v25967);
        float4 v25984 = image16.SampleLevel(filter2, float2(v25980, select(v25923, 0.375f, v25964)), 0.0f);
        float4 v25988 = image16.SampleLevel(filter2, float2(v25980, select(v25923, 0.125f, v25863)), 0.0f);
        float v25992 = select(v25923, v25988.y, v25870);
        float v25993 = select(v25923, v25988.z, v25871);
        float4 v25995 = image16.SampleLevel(filter2, float2(v25980, select(v25923, 0.625f, v25897)), 0.0f);
        float v26000 = select(v25923, v25995.x, v25872);
        float v26002 = v25978 * mad(v24637, saturate(v25967), 1.0f);
        float v26004 = select(v25923, (v25984.z * v26002), v25863);
        float v26007 = select(v25923, (v25984.y * v26002), asfloat(v24750));
        float v26009 = select(v25923, (v25984.x * v26002), v25864);
        float v26010 = select(v25923, 0.0f, v25964);
        float v26011 = select(v25923, 0.0f, select(v25958, v24589, v25890));
        float v26013 = select(v25923, (v25995.z * v26002), v24525);
        float v26014 = asfloat(select(v25923, asuint(v25995.y), v25873));
        float v26016 = select(v25923, (v26014 * v26002), v24637);
        float v26018 = max(max(v26009, v26007), v26004);
        float v26019 = select(v25923, v26018, v25867);
        float v26021 = select(v25923, (v25995.x * v26002), v24643);
        float v26023 = select(v25923, (v25988.z * v26002), v25894);
        float v26025 = select(v25923, (v25988.y * v26002), v25899);
        float v26027 = select(v25923, (v25988.x * v26002), v25897);
        float v26029 = select(v25923, (v24639.x * v26018), v25627);
        bool v26031 = select((v24607 > v25937), v25913, true);

        float v26086, v26087, v26088, v26089, v26090, v26091;
        float v26092, v26093;
        uint v26094;
        if (v26031)
        {
            uint v26084 = select(v25923, asuint(v25988.x), v25869);
            v26086 = v26013;
            v26087 = v26016;
            v26088 = v26021;
            v26089 = v25982;
            v26090 = v26010;
            v26091 = v26011;
            v26092 = v25977;
            v26093 = v25976;
            v26094 = v26084;
        }
        else
        {
            float4 v26033 = constants0[33u];
            float4 v26036 = constants0[34u];
            float v26042 = mad((-v26033.y), v25933, (1.0f - v26036.y));
            float4 v26043 = image22.SampleLevel(filter0, float2(mad(v26033.x, v25935, v26036.x), v26042), 0.0f);
            float4 v26047 = constants0[167u];
            float4 v26049 = constants0[179u];
            float v26053 = v26043.x - v25937;
            precise float v26055 = v26053 * rcp((1e-07f + v26047.w));
            float v26058 = saturate(select((v26053 == 0.0f), 0.0f, v26055));
            float v26060 = v26058 * v26043.z;
            uint v26061 = asuint(v26060);
            float v26062 = select((v25937 < (v26043.y - v26049.x)), 0.0f, 1.0f);
            if (!(0.0f < v26060))
            {
                v26086 = v26013;
                v26087 = v26016;
                v26088 = v26021;
                v26089 = 0.0f;
                v26090 = 0.0f;
                v26091 = 0.0f;
                v26092 = v26062;
                v26093 = 0.0f;
                v26094 = v26061;
            }
            else
            {
                float4 v26065 = constants0[51u];
                float4 v26069 = constants0[57u];
                float v26073 = v26065.z * v26060;
                float v26074 = v26065.y * v26060;
                float v26075 = v26065.x * v26060;
                float v26076 = mad(v26069.z, v26060, v26013);
                float v26077 = mad(v26069.y, v26060, v26016);
                float v26078 = mad(v26069.x, v26060, v26021);
                float v26080 = max(max(v26075, v26074), v26073);
                v26086 = v26076;
                v26087 = v26077;
                v26088 = v26078;
                v26089 = v26075;
                v26090 = v26074;
                v26091 = v26073;
                v26092 = v26062;
                v26093 = v26080;
                v26094 = v26061;
            }
        }
        float v26098 = saturate(mad((-(v25948 - v24770.x)), v24770.y, 1.0f));
        float v26105 = saturate(mad((-(v25948 - v24774.x)), v24774.y, 1.0f));
        float v26108 = mad(v24774.z, ((v26105 * v26105) * v26105), (v24770.z * ((v26098 * v26098) * v26098)));
        float v26109 = select(v25923, v26108, v25993);
        float v26111 = v24761.y * v26108;
        float v26112 = select(v25923, v26111, v26014);
        float v26115 = select(v25923, mad(v24761.x, v26108, v26089), v26089);
        float v26117 = select(v25923, mad(v24761.y, v26108, v26090), v26090);
        float v26119 = select(v25923, mad(v24761.z, v26108, v26091), v26091);
        float v26121 = select(v25923, mad(v24778.x, v26108, v26088), v26088);
        float v26123 = max(max((v24761.x * v26108), v26111), (v24761.z * v26108));
        float v26124 = select(v25923, v26123, v26000);
        float v26126 = select(v25923, mad(v24778.y, v26108, v26087), v26087);
        float v26128 = select(v25923, mad(v24778.z, v26108, v26086), v26086);
        bool v26129 = WaveActiveAnyTrue(v25923);

        float v26150, v26151;
        if (v26129)
        {
            float v26132 = -v25948;
            precise float v26133 = v26132 * v24753;
            float v26136 = select((v26132 == 0.0f), 0.0f, v26133) + 1.0f;
            float v26137 = saturate(v26136);
            float v26140 = mad(mad(v24765.z, v26137, v25935), v24768.x, 0.5f);
            float v26142 = mad(mad(v24765.w, v26137, v25933), v24768.x, 0.5f);
            float v26143 = select(v25923, v26142, asfloat(v26094));
            float4 v26144 = image24.SampleLevel(filter6, float2(select(v25923, v26140, v25992), v26143), 0.0f);
            float v26147 = select(v25923, (v26123 + v26093), v26093);
            float v26148 = select(v25923, v26144.x, v25992);
            v26150 = v26147;
            v26151 = v26148;
        }
        else
        {
            v26150 = v26093;
            v26151 = v25992;
        }
        bool v26154 = select((abs(v26151) > 0.0f), v25913, true);

        float v26173;
        uint v26174;
        if (v26154)
        {
            uint v26171 = select(v25923, 0u, v26094);
            v26173 = v25948;
            v26174 = v26171;
        }
        else
        {
            float4 v26159 = constants0[131u];
            float4 v26161 = constants0[169u];
            float v26164 = saturate(((v25948 - v23621.x) * v23621.z)) - (-0.05f + v26159.w);
            float v26167 = saturate(mad(-20.0f, v26164, 1.0f)) * v26151;
            uint v26169 = asuint((v26161.w * v26167));
            v26173 = v26167;
            v26174 = v26169;
        }
        float v26175 = asfloat(v26174);
        float v26179 = v179.x + v25935;
        float v26180 = select(v25923, v26179, v25935);
        float v26181 = v179.y + v25933;
        float v26182 = select(v25923, v26181, v25933);
        float v26183 = v179.z + v25937;
        float v26184 = select(v25923, v26183, v24883);
        float v26186 = select(v25923, mad(v24878.z, v26175, v26128), v26128);
        float v26187 = max((v24874.x * v26175), (v24874.y * v26175));
        float v26190 = select(v25923, mad(v24878.y, v26175, v26126), v26126);
        precise float v26191 = v26181 * v24891;
        precise float v26194 = v26179 * v24891;
        precise float v26197 = v26183 * v24891;
        float v26200 = v26150 + max(v26187, (v24874.z * v26175));
        float v26202 = select(v25923, mad(v24878.x, v26175, v26121), v26121);
        float v26203 = mad(select((v26181 == 0.0f), 0.0f, v26191), 0.5f, 0.5f);
        float v26205 = select(v25923, saturate(v26203), v26109);
        float v26206 = mad(select((v26179 == 0.0f), 0.0f, v26194), 0.5f, 0.5f);
        float v26208 = select(v25923, saturate(v26206), v26151);
        uint v26209 = asuint(v26208);
        float v26210 = mad(select((v26183 == 0.0f), 0.0f, v26197), 0.5f, 0.5f);
        float v26212 = select(v25923, saturate(v26210), v26124);
        uint v26213 = asuint(v26212);
        float v26214 = v26200 + v26019;
        float v26215 = select(v25923, v26214, v26173);
        float v26217 = select(v25923, mad(v24639.y, v26200, v26029), v26029);
        bool v26218 = 0.0f < v26205;
        bool v26219 = 0.0f < v26208;
        bool v26220 = 0.0f < v26212;
        float v26221 = select(v25923, 0.0f, v26019);
        float v26223 = select(v25923, mad(v24874.z, v26175, v26119), v26119);
        float v26225 = select(v25923, mad(v24874.y, v26175, v26117), v26117);
        float v26227 = select(v25923, mad(v24874.x, v26175, v26115), v26115);
        float v26228 = select(v25923, v26214, v26150);
        bool v26231 = select(and(v26220, and(v26219, v26218)), v25913, true);
        bool v26243 = 1.0f > v26212;
        bool v26242 = 1.0f > v26205;
        bool v26241 = 1.0f > v26208;
        bool v26249 = and(v26242, v26241);
        bool v26250 = and(v26243, v26249);
        bool v26251 = select(v26250, v26231, true);
        bool v26252 = !v26251;
        uint bounds26238 = votePair(wave, 160u, (!v26231), v26252);

        float v26892, v26893, v26894, v26895, v26896, v26897;
        float v26898, v26899, v26900, v26901, v26902, v26903;
        float v26904;
        uint v26905, v26906;
        if ((bounds26238 & 1u) == 0u)
        {
            v26892 = v26186;
            v26893 = v26190;
            v26894 = v26202;
            v26895 = v26227;
            v26896 = v26225;
            v26897 = v26223;
            v26898 = v26004;
            v26899 = v26007;
            v26900 = v26009;
            v26901 = v26217;
            v26902 = v26215;
            v26903 = v26221;
            v26904 = v26228;
            v26905 = v26174;
            v26906 = v26209;
        }
        else
        {
            bool v26246 = and(v26220, and(v26219, and(v26218, v25923)));
            float v26247 = select(v26246, 0.0f, v26221);
            float v26248 = select(v26246, v26215, v26228);
            if ((bounds26238 & 2u) == 0u)
            {
                v26892 = v26186;
                v26893 = v26190;
                v26894 = v26202;
                v26895 = v26227;
                v26896 = v26225;
                v26897 = v26223;
                v26898 = v26004;
                v26899 = v26007;
                v26900 = v26009;
                v26901 = v26217;
                v26902 = v26215;
                v26903 = v26247;
                v26904 = v26248;
                v26905 = v26174;
                v26906 = v26209;
            }
            else
            {
                // Test the two mask slices for this cell in increasing bit order.
                uint v26261 = asuint(v26112);
                bool inSecondVolume26264 = and(v26243, and(v26242, and(v26241, v26246)));
                float v26268 = v24871.x + -1.0f;
                float v26275 = min(v26268, float(uint((v24871.x * v26208))));
                float v26276 = min(v26268, float(uint((v24871.x * v26205))));
                float v26277 = min(v26268, float(uint((v24871.x * v26212))));
                uint v26280 = select(inSecondVolume26264, uint(v26275), v26174);
                uint v26282 = select(inSecondVolume26264, uint(v26276), v26209);
                uint v26283 = uint((v26277 * 2.0f));
                float v26284 = select(inSecondVolume26264, 0.0f, v26247);
                float v26285 = select(inSecondVolume26264, v26215, v26248);
                uint v26287 = 0u;
                float v26288 = v26186;
                float v26289 = v26190;
                float v26290 = v26202;
                float v26291 = v26227;
                float v26292 = v26225;
                float v26293 = v26223;
                float v26294 = v26004;
                float v26295 = v26007;
                float v26296 = v26009;
                float v26297 = v26217;
                float v26298 = v26215;
                float v26299 = v26284;
                float v26300 = v26285;
                uint v26301 = v26261;

                float v26872, v26873, v26874, v26875, v26876, v26877;
                float v26878, v26879, v26880, v26881, v26882, v26883;
                float v26884;
                [loop] while (true)
                {
                    uint v26303 = select(inSecondVolume26264, (v26287 + v26283), v26213);
                    uint4 v26304 = lightMasks.Load(int4(v26280, v26282, v26303, 0u));
                    uint union26564 = combinedMask(wave, 168u, v26287, select(inSecondVolume26264, v26304.x, 0u));

                    uint v26885;
                    if (union26564 == 0u)
                    {
                        v26872 = v26288;
                        v26873 = v26289;
                        v26874 = v26290;
                        v26875 = v26291;
                        v26876 = v26292;
                        v26877 = v26293;
                        v26878 = v26294;
                        v26879 = v26295;
                        v26880 = v26296;
                        v26881 = v26297;
                        v26882 = v26298;
                        v26883 = v26299;
                        v26884 = v26300;
                        v26885 = v26301;
                    }
                    else
                    {
                        uint v26567 = select(inSecondVolume26264, union26564, v26301);
                        uint v26568 = v26287 << 5u;
                        uint v26570 = 0u;
                        float v26571 = v26288;
                        float v26572 = v26289;
                        float v26573 = v26290;
                        float v26574 = v26291;
                        float v26575 = v26292;
                        float v26576 = v26293;
                        float v26577 = v26294;
                        float v26578 = v26295;
                        float v26579 = v26296;
                        float v26580 = v26297;
                        float v26581 = v26298;
                        float v26582 = v26299;
                        float v26583 = v26300;
                        uint v26584 = v26567;
                        uint remaining26569 = union26564;

                        float v26828, v26829, v26830, v26831, v26832, v26833;
                        uint v26834;
                        float v26846, v26848, v26850, v26853, v26856, v26858;
                        float v26862;
                        [loop] while (true)
                        {
                            uint v26613 = uint(firstbitlow(remaining26569));
                            uint v26614 = v26613 + v26568;
                            uint v26616 = v26614 * 9u;
                            uint v26618 = select(inSecondVolume26264, ((v26614 << 1u) | 1u), v26584);
                            float4 v26620 = lightTable[min(v26618, 0x07ffffffu)];
                            float v26621 = v26620.x;
                            float v26622 = v26620.y;
                            float v26623 = v26620.z;
                            uint v26642;
                            float3 localPosition = toVolumeSpace(lightRecords, v24869, v26616,
                                float3(v26180, v26182, v26184), v26642);
                            float v26737 = localPosition.y;
                            float v26743 = localPosition.z;
                            float v26748 = localPosition.x;
                            float v26767, v26768, v26769;

                            if (((v26642 >> 2u) & 1u) != 1u)
                            {
                                float v26762 = mad(v26748, v26748, mad(v26743, v26743, (v26737 * v26737)));
                                float v26765 = select((1.0f > sqrt(v26762)), 1.0f, 0.0f);
                                v26767 = v26765;
                                v26768 = v26765;
                                v26769 = v26765;
                            }
                            else
                            {
                                float v26752 = select((abs(v26748) < 1.0f), 1.0f, 0.0f);
                                float v26755 = select((abs(v26737) < 1.0f), 1.0f, 0.0f);
                                float v26758 = select((abs(v26743) < 1.0f), 1.0f, 0.0f);
                                v26767 = v26758;
                                v26768 = v26755;
                                v26769 = v26752;
                            }
                            uint v26771 = select(inSecondVolume26264, asuint(v26621), v26584);
                            float v26776 = ((0.003921569f * v26769) * v26768) * v26767;
                            uint v26779 = min(((((v26616 + 1447u) << 4u) + v24869) | 12u), 0x7fffffc0u);
                            uint v26787 = (v26642 >> 8u) & 31u;
                            float v26789 = v26776 * float((lightRecords.Load(v26779) & 255u));
                            float v26791 = v26789 * v26623;
                            float v26792 = v26789 * v26622;
                            float v26793 = asfloat(v26771);
                            float v26794 = v26789 * v26793;
                            float v26795 = select(inSecondVolume26264, v26794, v26793);

                            float v26835, v26836, v26837, v26838, v26839;
                            if ((v26642 & 3u) == 0u)
                            {
                                uint v26826 = asuint(v26795);
                                v26828 = v26574;
                                v26829 = v26575;
                                v26830 = v26576;
                                v26831 = v26577;
                                v26832 = v26578;
                                v26833 = v26579;
                                v26834 = v26826;
                                v26835 = v26792;
                                v26836 = v26791;
                                v26837 = 0.0f;
                                v26838 = 0.0f;
                                v26839 = 0.0f;
                            }
                            else
                            {
                                float v26797 = 1.0f - v26789;
                                precise float v26801 = 0.0f - v26583;
                                precise float v26802 = 0.0f - v26580;
                                float v26804 = select(inSecondVolume26264, (v26797 * v26579), v26579);
                                float v26806 = select(inSecondVolume26264, (v26797 * v26578), v26578);
                                float v26808 = select(inSecondVolume26264, (v26797 * v26577), v26577);
                                precise float v26809 = 0.0f - v26581;
                                float v26810 = -v26789;
                                float v26812 = select(inSecondVolume26264, mad(v26810, v26574, v26574), v26574);
                                float v26814 = select(inSecondVolume26264, mad(v26810, v26575, v26575), v26575);
                                float v26816 = select(inSecondVolume26264, mad(v26810, v26576, v26576), v26576);
                                float v26818 = select(inSecondVolume26264, ((v26794 - v26573) * v26789), v26793);
                                uint v26819 = asuint(v26818);
                                float v26820 = (v26792 - v26572) * v26789;
                                float v26821 = (v26791 - v26571) * v26789;
                                float v26822 = v26801 * v26789;
                                float v26823 = v26802 * v26789;
                                float v26824 = v26809 * v26789;
                                v26828 = v26812;
                                v26829 = v26814;
                                v26830 = v26816;
                                v26831 = v26808;
                                v26832 = v26806;
                                v26833 = v26804;
                                v26834 = v26819;
                                v26835 = v26820;
                                v26836 = v26821;
                                v26837 = v26823;
                                v26838 = v26822;
                                v26839 = v26824;
                            }
                            uint v26841 = 1u << (v26613 & 31u);
                            v26846 = select(inSecondVolume26264, (v26583 + v26838), v26583);
                            v26848 = select(inSecondVolume26264, (v26580 + v26837), v26580);
                            v26850 = select(inSecondVolume26264, (v26571 + v26836), v26571);
                            v26853 = select(inSecondVolume26264, (v26572 + v26835), v26572);
                            v26856 = select(inSecondVolume26264, (v26573 + asfloat(v26834)), v26573);
                            v26858 = select(inSecondVolume26264, (v26839 + v26581), v26581);
                            float v26860 = mad((0.032258064f * (-1.0f + v26582)), float(v26787), (1.0f - v26582));
                            v26862 = select(inSecondVolume26264, mad(v26860, v26789, v26582), v26582);
                            uint v26863 = v26570 + 1u;
                            bool v26865 = or((remaining26569 == v26841), (v26863 >= 4096u));
                            if (v26865) break;
                            uint v26867 = v26841 ^ remaining26569;
                            uint v26868 = select(inSecondVolume26264, v26867, v26834);
                            v26570 = v26863;
                            v26571 = v26850;
                            v26572 = v26853;
                            v26573 = v26856;
                            v26574 = v26828;
                            v26575 = v26829;
                            v26576 = v26830;
                            v26577 = v26831;
                            v26578 = v26832;
                            v26579 = v26833;
                            v26580 = v26848;
                            v26581 = v26858;
                            v26582 = v26862;
                            v26583 = v26846;
                            v26584 = v26868;
                            remaining26569 = v26867;
                        }
                        v26872 = v26850;
                        v26873 = v26853;
                        v26874 = v26856;
                        v26875 = v26828;
                        v26876 = v26829;
                        v26877 = v26830;
                        v26878 = v26831;
                        v26879 = v26832;
                        v26880 = v26833;
                        v26881 = v26848;
                        v26882 = v26858;
                        v26883 = v26862;
                        v26884 = v26846;
                        v26885 = v26834;
                    }
                    uint v26886 = v26287 + 1u;
                    if (v26886 == 2u) break;
                    v26287 = v26886;
                    v26288 = v26872;
                    v26289 = v26873;
                    v26290 = v26874;
                    v26291 = v26875;
                    v26292 = v26876;
                    v26293 = v26877;
                    v26294 = v26878;
                    v26295 = v26879;
                    v26296 = v26880;
                    v26297 = v26881;
                    v26298 = v26882;
                    v26299 = v26883;
                    v26300 = v26884;
                    v26301 = v26885;
                }
                v26892 = v26872;
                v26893 = v26873;
                v26894 = v26874;
                v26895 = v26875;
                v26896 = v26876;
                v26897 = v26877;
                v26898 = v26878;
                v26899 = v26879;
                v26900 = v26880;
                v26901 = v26881;
                v26902 = v26882;
                v26903 = v26883;
                v26904 = v26884;
                v26905 = v26280;
                v26906 = v26282;
            }
        }
        bool v26907 = 0.0f < v26902;
        float v26908 = rcp(v26902);
        precise float v26909 = v26908 * v26901;
        precise float v26913 = v26908 * v26904;
        float v26916 = select(v26907, select((v26901 == 0.0f), 0.0f, v26909), v26901);
        float v26917 = select(v25923, v26916, v26902);
        float v26918 = select(v26907, select((v26904 == 0.0f), 0.0f, v26913), 1.0f);
        float v26919 = select(v25923, v26918, v26901);
        float v26920 = select(v25923, 0.0f, v26904);
        float v26921 = select(v25923, 0.0f, asfloat(v26905));
        bool v26923 = select((0.0f == v26903), v25913, true);

        float v27150, v27151, v27152, v27153;
        uint v27154;
        if (v26923)
        {
            uint v27148 = select(v25923, 0u, v26906);
            v27150 = v26182;
            v27151 = v26180;
            v27152 = v26920;
            v27153 = v26921;
            v27154 = v27148;
        }
        else
        {
            float4 v26925 = constants1[33u];
            float4 v26930 = constants1[34u];
            float4 v26935 = constants1[35u];
            float v26946 = mad(v26925.z, v26184, mad(v26925.y, v26182, (v26925.x * v26180)));
            float v26947 = mad(v26930.z, v26184, mad(v26930.y, v26182, (v26930.x * v26180)));
            float v26948 = mad(v26935.z, v26184, mad(v26935.y, v26182, (v26935.x * v26180)));
            float v26949 = v26925.w + v26946;
            float v26950 = v26930.w + v26947;
            float v26951 = v26935.w + v26948;
            float v26952 = mad(v26949, 2.0f, -1.0f);
            float v26953 = mad(v26950, 2.0f, -1.0f);
            bool v26960 = or((abs(v26953) > 1.0f), (abs(v26952) > 1.0f));
            float v26961 = select(v26960, 0.0f, v26949);
            uint v26962 = select(v26960, 0x3f800000u, (0x7fffffffu & asuint(v26953)));
            float v26963 = select(v26960, 0.0f, v26950);
            float v26964 = select(v26960, 0.0f, v26948);

            uint v26981;
            float v26982, v26983, v26984;
            if (v26960)
            {
                v26981 = v26962;
                v26982 = v26961;
                v26983 = v26963;
                v26984 = v26964;
            }
            else
            {
                float v26970 = max(asfloat((0x7fffffffu & asuint(v26952))), asfloat(v26962));
                uint v26974 = asuint(saturate((10.0f * (-0.9f + v26970))));
                float4 v26975 = image20.SampleLevel(filter2, float2(v26949, v26950), 1.0f);
                float v26976 = v26975.x;
                float v26977 = v26975.y;
                float v26978 = v26975.z;
                v26981 = v26974;
                v26982 = v26976;
                v26983 = v26977;
                v26984 = v26978;
            }
            float v26992 = min(v26984, max(0.0f, mad(v26983, v26951, (-v26982))));
            precise float v26994 = 0.25f * log2((0.000125f * v25937));
            float3 v27002 = asfloat(probeData.Load3((1996u + v23627)));
            float4 v27006 = constants0[134u];
            float4 v27008 = constants0[148u];
            float4 v27011 = constants0[161u];
            float4 v27013 = constants0[162u];
            uint4 v27015 = asuint(constants1[3u]);
            float4 v27018 = constants0[68u];
            float4 v27021 = constants0[69u];
            float4 v27026 = ramp21.SampleLevel(filter2, exp2(v26994), 0.0f);
            float v27030 = mad(v27002.z, v26180, v27002.x);
            float v27031 = mad(v27002.z, v26182, v27002.y);
            float v27032 = mad(v27008.z, max(max(v26895, v26896), v26897), -1.0f);
            float v27034 = saturate((v27006.w * v25937));
            float v27035 = v27011.z * v26092;
            float4 v27037 = layers13.SampleLevel(filter2, float3(v27030, v27031, 0.0f), 0.0f);
            float4 v27041 = layers23.SampleLevel(filter2, float3(v27030, v27031, 0.0f), 0.0f);
            float v27047 = saturate((v27032 * select(isinf(-2.0f), 2.0f, -2.0f)));
            float v27048 = v27013.w * v26900;
            precise float v27049 = exp2((-1.442695f * v26992)) + v27018.y;
            float v27050 = saturate(v27049);
            float v27052 = asfloat(params1.Load((1224u + v24605)));
            float v27055 = v27047 * v26917;
            float v27059 = asfloat(params2.Load((240u + ((v23624.y >> 2u) & 12u))));
            float v27065 = mad((-v27055), v27055, 1.0f);
            float v27067 = mad((v27018.z - v27050), asfloat(v26981), v27050);
            float v27068 = select((v27015.w == 0u), v26919, 1.0f);
            float v27070 = mad((-(v24572 + v24572)), v27055, mad(v27055, v27055, 1.0f));
            float v27072 = v27067 * v26092;
            float v27075 = saturate((1.3333334f * (-0.25f + v27067)));
            float v27079 = v26025 * v27075;
            float v27080 = v26027 * v27075;
            precise float v27081 = v26023 * v27075;
            precise float v27082 = 1.5f * log2(v27070);
            float v27086 = max(min(v27079, 0.0f), min(max(v27079, 0.0f), v27052));
            float v27090 = max(min(v27080, 0.0f), min(max(v27080, 0.0f), v27052));
            float v27094 = max(min(v27081, 0.0f), min(max(v27081, 0.0f), v27052));
            precise float v27100 = v27065 * rcp(exp2(v27082));
            float v27103 = 0.07957747f * select((v27065 == 0.0f), 0.0f, v27100);
            float v27109 = v27059 * ((v27021.z * v27072) * v27026.z);
            float v27121 = exposure * (0.88622755f * (v27041.x - v27037.x));
            float v27122 = exposure * (0.88622755f * (v27041.y - v27037.y));
            float v27124 = exposure * (0.88622755f * (v27041.z - v27037.z));
            float v27125 = mad(v27121, v27034, (exposure * (0.88622755f * v27037.x)));
            float v27126 = mad(v27122, v27034, (exposure * (0.88622755f * v27037.y)));
            float v27127 = mad(v27124, v27034, (exposure * (0.88622755f * v27037.z)));
            float v27131 = (v27125 * v26919) * v27035;
            float v27132 = (v27126 * v26919) * v27035;
            float v27133 = (v27127 * v26919) * v27035;
            float v27134 = mad((v27059 * ((v27021.x * v27072) * v27026.x)), v27103, v27131);
            float v27136 = mad((v27059 * ((v27021.y * v27072) * v27026.y)), v27103, v27132);
            float v27141 = mad(v27136, v26896, ((v27013.w * v26899) * v27132));
            float v27142 = mad(mad(v27109, v27103, v27133), v26897, ((v27013.w * v26898) * v27133));
            float v27143 = mad((v27090 * v26092), v27068, mad(v27134, v26895, (v27048 * v27131)));
            uint v27144 = asuint(v27143);
            float v27145 = mad((v27086 * v26092), v27068, v27141);
            float v27146 = mad((v27094 * v26092), v27068, v27142);
            v27150 = v27109;
            v27151 = v27048;
            v27152 = v27146;
            v27153 = v27145;
            v27154 = v27144;
        }
        float v27155 = -1.442695f * v25926;
        float v27163 = exp2((v27155 * v26894));
        float v27164 = exp2((v27155 * v26893));
        float v27165 = select(v25923, v27164, v27150);
        float v27166 = exp2((v27155 * v26892));
        precise float v27167 = 1.0f - v27163;
        precise float v27168 = 1.0f - v27164;
        precise float v27172 = 1.0f - v27166;
        float v27175 = (v27167 * asfloat(v27154)) * rcp(max(1e-06f, v26894));
        float v27176 = select(v25923, v27175, v27151);
        float v27178 = (v27168 * v27153) * rcp(max(1e-06f, v26893));
        float v27180 = select(v25923, mad(v27175, v25883, v25907), v25907);
        precise float v27181 = v27163 * v25883;
        float v27185 = select(or((v27163 == 0.0f), (v25883 == 0.0f)), 0.0f, v27181);
        float v27186 = select(v25923, v27185, v25883);
        float v27187 = (v27172 * v27152) * rcp(max(1e-06f, v26892));
        float v27188 = select(v25923, v27187, v26892);
        float v27190 = select(v25923, mad(v27178, v25885, v25909), v25909);
        precise float v27191 = v27164 * v25885;
        float v27195 = select(or((v27164 == 0.0f), (v25885 == 0.0f)), 0.0f, v27191);
        float v27196 = select(v25923, v27195, v25885);
        float v27198 = select(v25923, mad(v27187, v25887, v25905), v25905);
        precise float v27199 = v27166 * v25887;
        float v27203 = select(or((v27166 == 0.0f), (v25887 == 0.0f)), 0.0f, v27199);
        float v27204 = select(v25923, v27203, v25887);
        v27207 = v27165;
        v27208 = v27176;
        v27209 = v27188;
        v27210 = v27204;
        v27211 = v27196;
        v27212 = v27186;
        v27213 = v27198;
        v27214 = v27190;
        v27215 = v27180;
    }
    precise float v27216 = -1.0f + v27211;
    precise float v27217 = -1.0f + v27210;
    precise float v27218 = -1.0f + v27212;
    float v27220 = select(v24375, (v27215 * v24236), v27212);
    float v27222 = select(v24375, (v27214 * v24236), v27211);
    float v27224 = select(v24375, mad(v27216, v24237, 1.0f), v27209);
    float v27226 = select(v24375, mad(v27217, v24236, 1.0f), v27207);
    float v27228 = select(v24375, mad(v27218, v24237, 1.0f), v27210);
    uint v27231 = asuint(select(v24375, (v27213 * v24237), v27208));
    result.v27235 = v27226;
    result.v27236 = v27231;
    result.v27237 = v27224;
    result.v27238 = v27228;
    result.v27239 = v27222;
    result.v27240 = v27220;
    return result;
}

struct ScanEnvironmentLightsResult
{
    float v28352, v28353, v28354;
};

ScanEnvironmentLightsResult scanEnvironmentLights(
    uint wave, uint4 dispatchWords, float v27485, float v27495, float v27496, float v27526, uint v27568,
    uint v27581, uint v27582)
{
    ScanEnvironmentLightsResult result;
    // This last mask is local to a single wave.
    float v27587 = sqrt(v27526);
    float v27588 = 5e-06f * v27587;
    float v27589 = 0.025f * v27587;
    uint v27591 = 0u;
    float v27592 = 0.0f;
    float v27593 = 0.0f;
    float v27594 = 0.0f;

    float v28345, v28346, v28347;
    [loop] while (true)
    {
        uint v27613;
        if (v27591 == 0u)
        {
            v27613 = v27581;
        }
        else
        {
            uint v27600 = (1u << ((v27591 + 0xffffffffu) & 31u)) & v27582;

            uint v27610;
            if (0u != v27600)
            {
                float4 v27606 = values10[min((v27591 + v27568), 0x07ffffffu)];
                uint v27608 = asuint(v27606.x);
                v27610 = v27608;
            }
            else
            {
                v27610 = 0u;
            }
            v27613 = v27610;
        }
        uint v27614 = WaveActiveBitOr(v27613);
        if (v27614 == 0u)
        {
            v28345 = v27592;
            v28346 = v27593;
            v28347 = v27594;
        }
        else
        {
            uint v27618 = (v27591 << 5u) + 0xfffffff8u;
            uint v27620 = 0u;
            float v27621 = v27592;
            float v27622 = v27593;
            float v27623 = v27594;
            uint v27624 = v27614;

            float v28333, v28334, v28335;
            [loop] while (true)
            {
                uint v27625 = uint(firstbitlow(v27624));
                uint v27627 = 1u << (v27625 & 31u);
                if (0u != (v27627 & v27613))
                {
                    uint v27633 = (v27618 + v27625) << 9u;
                    uint v27635 = (dispatchWords.y >> 28u) & 12u;
                    uint v27636 = v27633 + v27635;
                    float3 v27638 = asfloat(data0.Load3(min(v27636, 0x7fffffc0u)));
                    uint v27643 = (v27633 + 16u) + v27635;
                    uint3 v27645 = data0.Load3(min(v27643, 0x7fffffc0u));
                    uint v27649 = 0x7fffffc0u - v27635;
                    uint4 v27652 = data0.Load4((min((v27633 | 32u), v27649) + v27635));
                    float v27658 = f16tof32((v27645.y >> 16u));
                    float v27660 = v27638.y - v27496;
                    float v27661 = v27638.x - v27495;
                    float v27663 = f16tof32((v27652.x >> 16u));
                    float v27665 = v27638.z - v27485;
                    float v27666 = f16tof32(v27645.y);
                    float v27668 = f16tof32(v27652.x);
                    float v27671 = f16tof32(v27645.z);
                    float v27672 = mad(v27671, v27671, mad(v27666, v27666, (v27658 * v27658)));
                    float v27675 = f16tof32(v27652.y);
                    float v27676 = mad(v27675, v27675, mad(v27668, v27668, (v27663 * v27663)));
                    float v27679 = rsqrt(max(v27672, 1.1754944e-38f));
                    float v27680 = mad(v27665, v27665, mad(v27661, v27661, (v27660 * v27660)));
                    float v27682 = rsqrt(max(v27676, 1.1754944e-38f));
                    float v27684 = rsqrt(max(v27680, 1.1754944e-38f));
                    float v27685 = v27679 * v27666;
                    float v27686 = v27679 * v27658;
                    float v27687 = v27679 * v27671;
                    float v27688 = v27682 * v27663;
                    float v27689 = v27682 * v27668;
                    float v27690 = v27682 * v27675;
                    float v27694 = v27684 * v27661;
                    float v27695 = v27684 * v27660;
                    float v27696 = v27684 * v27665;
                    float v27698 = mad(v27690, v27686, (-(v27688 * v27687)));
                    float v27700 = mad(v27689, v27687, (-(v27690 * v27685)));
                    float v27702 = mad(v27688, v27685, (-(v27689 * v27686)));
                    uint v27707 = v27643 >= 0x7fffffc0u ? v27645.x : v27645.z;

                    float v27779;
                    if ((v27645.z & 0x00020000u) != 0u)
                    {
                        v27779 = 0.0f;
                    }
                    else
                    {
                        float v27711 = select((((v27707 >> 20u) & 1u) == 1u), 0.0f, 1.0f);

                        float v27763;
                        if ((v27707 & 0x01000000u) == 0u)
                        {
                            v27763 = v27711;
                        }
                        else
                        {
                            uint v27718 = data0.Load(min(((v27633 + 60u) + v27635), 0x7fffffc0u));

                            float v27752;
                            if (v27718 < 0x01000000u)
                            {
                                v27752 = 1.0f;
                            }
                            else
                            {
                                uint v27722 = v27718 >> 24u;
                                uint v27724 = 0u;
                                float v27725 = 1.0f;

                                float v27748;
                                [loop] while (true)
                                {
                                    uint v27727 = v27724 + 1u;
                                    uint v27732 = min((v27633 + (((v27724 << 5u) | 16u) + 144u)), v27649);
                                    float4 v27734 = asfloat(data0.Load4((v27732 + v27635)));
                                    float v27742 = mad((-v27661), v27734.x, ((-v27660) * v27734.y));
                                    float v27745 = mad((-v27665), v27734.z, v27742) + v27734.w;
                                    float v27746 = saturate(v27745);
                                    v27748 = (v27746 * v27746) * v27725;
                                    if (v27727 >= v27722) break;
                                    v27724 = v27727;
                                    v27725 = v27748;
                                }
                                v27752 = v27748;
                            }
                            float v27759 = select((((v27707 >> 27u) & 1u) == 1u), (1.0f - v27752), v27752);
                            float v27760 = v27711 * v27759;
                            v27763 = v27760;
                        }
                        float v27770 = rcp(max(0.0001f, v27588)) * f16tof32(v27652.w);
                        uint v27772 = v27645.x >> 17u;
                        float v27776 = (f16tof32((32736u & v27772)) * v27763) * saturate(v27770);
                        v27779 = v27776;
                    }

                    float v28320, v28321, v28322, v28323;
                    if (or((0.0f < v27779), (0.0f > v27779)))
                    {
                        uint v27790 = v27707 >> 30u;
                        float v27793 = f16tof32(v27652.w);
                        float v27794 = v27793 * v27793;
                        float v27796 = mad(v27665, v27687, mad(v27661, v27685, (v27660 * v27686)));
                        float2 v27799 = asfloat(data0.Load2(min(((v27633 + 56u) + v27635), 0x7fffffc0u)));
                        float2 v27807 = asfloat(data0.Load2(min(((v27633 + 88u) + v27635), 0x7fffffc0u)));
                        float v27809 = v27807.y;
                        float v27810 = f16tof32(asuint(v27799.y));

                        float v28302, v27987, v27988, v27990;
                        if (v27790 != 1u)
                        {
                            if (v27790 != 0u)
                            {
                                float v27931 = f16tof32((v27652.w >> 16u));
                                if (v27790 != 2u)
                                {
                                    float v28300;
                                    if (-0.0f > v27796)
                                    {
                                        float v27995 = f16tof32(v27652.w);
                                        uint v27996 = asuint(v27995);
                                        uint v27997 = asuint(v27931);
                                        float v28005 = -v27661;
                                        float v28012 = mad((-v27700), v27931, mad(v27995, (-v27688), v27660));
                                        float v28013 = mad(v27698, v27931, mad(v27689, v27995, v27661));
                                        float v28014 = -v27665;
                                        float v28015 = mad(v28014, v27690, mad(v28005, v27689, (-(v27660 * v27688))));
                                        float v28016 = mad(v28014, v27702, mad(v28005, v27698, (-(v27660 * v27700))));
                                        float v28017 = mad(v27700, v27931, mad(v27688, v27995, v27660));
                                        float v28019 = mad((-v27702), v27931, mad(v27995, (-v27690), v27665));
                                        bool v28022 = 0.0f <= v28015;
                                        float v28023 = -v28016;
                                        float v28024 = -v27660;
                                        bool v28028 = 0.0f <= v28016;
                                        uint v28030 = select(v28022, v27996, (v27996 ^ 0x80000000u));
                                        float v28034 = -asfloat(v28030);
                                        float v28035 = mad(v28034, v27688, mad(v28023, v27700, v28024));
                                        float v28036 = mad(v28034, v27689, mad(v28023, v27698, v28005));
                                        float v28037 = mad(v28034, v27690, mad(v28023, v27702, v28014));
                                        float v28039 = mad(v27690, v27995, (-(v27702 * v27931)));
                                        float v28040 = (v27807.x * v27779) * saturate(mad(v27680, v27810, v27799.x));
                                        float v28043 = mad(v28037, v28037, mad(v28036, v28036, (v28035 * v28035)));
                                        float v28045 = rsqrt(max(v28043, 1.1754944e-38f));
                                        float v28052 = mad(v27688, v27995, (-(v27700 * v27931)));
                                        float v28053 = -v28015;
                                        float v28055 = mad((v28045 * v28036), v27689, ((v28045 * v28035) * v27688));
                                        uint4 v28058 = data0.Load4(min(v27636, 0x7fffffc0u));
                                        uint4 v28061 = data0.Load4(min(v27643, 0x7fffffc0u));
                                        uint v28064 = asuint(mad((v28045 * v28037), v27690, v28055));
                                        float v28068 = mad(v27689, v27995, (-(v27698 * v27931)));
                                        uint v28073 = select(v28028, v27997, (v27997 ^ 0x80000000u));
                                        float v28075 = mad((-v27698), v27931, mad(v27995, (-v27689), v27661));
                                        float v28076 = mad(v27702, v27931, mad(v27690, v27995, v27665));
                                        uint v28078 = select(v28022, (v28064 ^ 0x80000000u), v28064);
                                        float v28080 = -asfloat(v28073);
                                        float v28081 = mad(v28080, v27700, mad(v28053, v27688, v28024));
                                        float v28082 = mad(v28080, v27698, mad(v28053, v27689, v28005));
                                        float v28083 = mad(v28080, v27702, mad(v28053, v27690, v28014));
                                        float v28086 = f16tof32(v28058.w) * v27680;
                                        float v28091 = mad(asfloat(v28078), f16tof32(v28061.w), f16tof32((v28061.w >> 16u)));
                                        float v28092 = saturate(v28091);
                                        float v28097 = mad(v28083, v28083, mad(v28082, v28082, (v28081 * v28081)));
                                        float v28098 = saturate(mad((-v28086), v28086, 1.0f)) * v28092;
                                        float v28100 = rsqrt(max(v28097, 1.1754944e-38f));
                                        float v28106 = mad((v28100 * v28082), v27698, ((v28100 * v28081) * v27700));
                                        float v28109 = v28039 + v27665;
                                        float v28110 = v27665 - v28039;
                                        uint v28112 = asuint(mad((v28100 * v28083), v27702, v28106));
                                        float v28113 = mad(v28019, v28019, mad(v28075, v28075, (v28012 * v28012)));
                                        float v28114 = v28052 + v27660;
                                        float v28115 = v28068 + v27661;
                                        float v28117 = v27660 - v28052;
                                        float v28119 = rsqrt(max(v28113, 1.1754944e-38f));
                                        float v28121 = v27661 - v28068;
                                        float v28122 = mad(v28076, v28076, mad(v28013, v28013, (v28017 * v28017)));
                                        uint v28124 = select(v28028, (v28112 ^ 0x80000000u), v28112);
                                        float v28127 = rsqrt(max(v28122, 1.1754944e-38f));
                                        float v28132 = mad(asfloat(v28124), f16tof32(v27652.z), f16tof32((v27652.z >> 16u)));
                                        float v28133 = saturate(v28132);
                                        float v28134 = v28119 * v28075;
                                        float v28136 = mad(v28109, v28109, mad(v28115, v28115, (v28114 * v28114)));
                                        float v28137 = v28119 * v28012;
                                        float v28138 = v28119 * v28019;
                                        float v28139 = v28098 * v28133;
                                        float v28142 = rsqrt(max(v28136, 1.1754944e-38f));
                                        float v28143 = v28127 * v28076;
                                        float v28145 = mad(v28110, v28110, mad(v28121, v28121, (v28117 * v28117)));
                                        float v28147 = rsqrt(max(v28145, 1.1754944e-38f));
                                        float v28148 = v28142 * v28115;
                                        float v28149 = v28142 * v28114;
                                        float v28150 = v28142 * v28109;
                                        float v28151 = v28127 * v28013;
                                        float v28152 = v28127 * v28017;
                                        float v28156 = v28147 * v28121;
                                        float v28157 = v28147 * v28117;
                                        float v28158 = v28147 * v28110;
                                        float v28160 = mad(v28150, v28137, (-(v28149 * v28138)));
                                        float v28163 = mad(v28151, v28150, (-(v28143 * v28148)));
                                        float v28166 = mad(v28149, v28134, (-(v28148 * v28137)));
                                        float v28168 = mad(v28148, v28138, (-(v28150 * v28134)));
                                        float v28170 = mad(v28143, v28149, (-(v28152 * v28150)));
                                        float v28173 = mad(v28152, v28148, (-(v28151 * v28149)));
                                        float v28176 = mad(v28156, v28143, (-(v28158 * v28151)));
                                        float v28179 = mad(v28158, v28152, (-(v28157 * v28143)));
                                        float v28182 = mad(v28157, v28151, (-(v28156 * v28152)));
                                        float v28185 = mad(v28157, v28138, (-(v28158 * v28137)));
                                        float v28189 = mad(v28158, v28134, (-(v28156 * v28138)));
                                        float v28192 = mad(v28156, v28137, (-(v28157 * v28134)));
                                        float v28198 = mad(v28166, v28166, mad(v28160, v28160, (v28168 * v28168)));
                                        float v28199 = mad(v28173, v28173, mad(v28170, v28170, (v28163 * v28163)));
                                        float v28200 = mad(v28182, v28182, mad(v28179, v28179, (v28176 * v28176)));
                                        float v28202 = rsqrt(max(v28198, 1.1754944e-38f));
                                        float v28204 = rsqrt(max(v28199, 1.1754944e-38f));
                                        float v28205 = v28202 * v28160;
                                        float v28206 = v28202 * v28168;
                                        float v28209 = rsqrt(max(v28200, 1.1754944e-38f));
                                        float v28210 = v28202 * v28166;
                                        float v28211 = v28204 * v28163;
                                        float v28212 = v28204 * v28170;
                                        float v28214 = v28204 * v28173;
                                        float v28216 = mad(v28192, v28192, mad(v28185, v28185, (v28189 * v28189)));
                                        float v28217 = v28209 * v28176;
                                        float v28218 = v28209 * v28179;
                                        float v28220 = v28209 * v28182;
                                        float v28222 = rsqrt(max(v28216, 1.1754944e-38f));
                                        float v28224 = mad(v28210, v28214, mad(v28205, v28212, (v28206 * v28211)));
                                        float v28227 = abs(v28224);
                                        float v28230 = v28222 * v28189;
                                        float v28231 = v28222 * v28185;
                                        float v28232 = mad(v28214, v28220, mad(v28212, v28218, (v28211 * v28217)));
                                        float v28233 = mad(mad(-0.0043601324f, v28227, 0.019467467f), v28227, -0.045130268f);
                                        float v28234 = v28222 * v28192;
                                        float v28241 = abs(v28232);
                                        float v28244 = mad(mad(v28233, v28227, 0.08797309f), v28227, -0.21453293f);
                                        float v28245 = sqrt((1.0f - v28227));
                                        float v28246 = mad(v28220, v28234, mad(v28218, v28231, (v28217 * v28230)));
                                        float v28247 = mad(mad(-0.0043601324f, v28241, 0.019467467f), v28241, -0.045130268f);
                                        float v28248 = mad(v28234, v28210, mad(v28231, v28205, (v28230 * v28206)));
                                        float v28249 = mad(v28244, v28227, 1.5707964f);
                                        float v28251 = abs(v28246);
                                        float v28254 = abs(v28248);
                                        float v28258 = mad(mad(-0.0043601324f, v28251, 0.019467467f), v28251, -0.045130268f);
                                        float v28262 = mad(mad(v28247, v28241, 0.08797309f), v28241, -0.21453293f);
                                        float v28265 = mad(mad(-0.0043601324f, v28254, 0.019467467f), v28254, -0.045130268f);
                                        float v28266 = sqrt((1.0f - v28241));
                                        float v28267 = mad(v28262, v28241, 1.5707964f);
                                        float v28268 = mad(mad(v28258, v28251, 0.08797309f), v28251, -0.21453293f);
                                        float v28270 = sqrt((1.0f - v28251));
                                        float v28272 = select((-0.0f > v28224), (v28249 * v28245), mad((-v28249), v28245, 3.1415927f));
                                        float v28274 = mad(v28268, v28251, 1.5707964f);
                                        float v28275 = (v28040 * mad(-2.0f, v28092, 3.0f)) * mad(v28133, -2.0f, 3.0f);
                                        float v28279 = mad(mad(v28265, v28254, 0.08797309f), v28254, -0.21453293f);
                                        float v28280 = sqrt((1.0f - v28254));
                                        float v28286 = mad(v28279, v28254, 1.5707964f);
                                        float v28287 = select((-0.0f > v28232), (v28267 * v28266), mad((-v28267), v28266, 3.1415927f));
                                        float v28293 = select((-0.0f > v28246), (v28274 * v28270), mad((-v28274), v28270, 3.1415927f));
                                        float v28295 = select((-0.0f > v28248), (v28286 * v28280), mad((-v28286), v28280, 3.1415927f));
                                        float v28296 = (((-6.2831855f + v28272) + v28287) + v28293) + v28295;
                                        float v28298 = (v28275 * (v28139 * v28139)) * max(0.0f, v28296);
                                        v28300 = v28298;
                                    }
                                    else
                                    {
                                        v28300 = 0.0f;
                                    }
                                    v28302 = v28300;
                                }
                                else
                                {
                                    float4 v27935 = asfloat(data0.Load4(min(v27636, 0x7fffffc0u)));
                                    float v27941 = v27931 * v27686;
                                    float v27942 = v27931 * v27685;
                                    float v27943 = v27931 * v27687;
                                    float v27946 = mad(v27943, v27943, mad(v27942, v27942, (v27941 * v27941)));
                                    float v27947 = mad(-0.5f, v27931, -0.0f);
                                    float v27948 = mad(v27686, v27947, v27935.y);
                                    float v27949 = mad(v27685, v27947, v27935.x);
                                    float v27950 = mad(v27687, v27947, v27935.z);
                                    float v27958 = mad((v27495 - v27949), v27942, ((v27496 - v27948) * v27941));
                                    float v27959 = mad((v27485 - v27950), v27943, v27958);
                                    precise float v27960 = v27959 * rcp(v27946);
                                    float v27963 = saturate(select((v27959 == 0.0f), 0.0f, v27960));
                                    float v27964 = mad(v27963, v27941, (v27948 - v27496));
                                    float v27966 = mad(v27963, v27942, (v27949 - v27495));
                                    float v27968 = mad(v27963, v27943, (v27950 - v27485));
                                    float v27970 = mad(v27968, v27968, mad(v27966, v27966, (v27964 * v27964)));
                                    float v27972 = v27970 * f16tof32(asuint(v27935.w));
                                    float v27978 = saturate(mad((-v27972), v27972, 1.0f));
                                    precise float v27982 = v27794 * rcp((v27970 + v27589));
                                    float v27984 = select((v27794 == 0.0f), 0.0f, v27982);
                                    float v27985 = ((v27978 * v27978) * v27779) * saturate(mad(v27810, v27970, v27799.x));
                                    v27987 = v27985;
                                    v27988 = v27984;
                                    v27990 = (v27807.x * v27988) * v27987;
                                    v28302 = v27990;
                                }
                            }
                            else
                            {
                                uint v27911 = data0.Load(min(((v27633 + 12u) + v27635), 0x7fffffc0u));
                                precise float v27914 = rcp((v27680 + v27589)) * v27794;
                                float v27917 = v27807.x * select((v27794 == 0.0f), 0.0f, v27914);
                                float v27919 = f16tof32(v27911) * v27680;
                                float v27924 = saturate(mad((-v27919), v27919, 1.0f));
                                float v27927 = ((v27924 * v27924) * v27779) * saturate(mad(v27680, v27810, v27799.x));
                                float v27928 = v27917 * v27927;
                                v28302 = v27928;
                            }
                        }
                        else
                        {
                            uint v27812 = asuint(v27809);
                            float v27816 = mad(v27686, v27796, (-v27660));
                            float v27821 = mad(v27685, v27796, (-v27661));
                            float v27825 = mad(v27687, v27796, (-v27665));
                            float v27827 = max(0.0f, ((-v27796) - f16tof32((v27812 >> 16u))));
                            float v27836 = saturate((v27827 * f16tof32(v27812)));
                            float v27837 = mad((-v27687), v27696, mad(v27685, (-v27694), (-(v27686 * v27695))));
                            float v27839 = mad(v27825, v27825, mad(v27821, v27821, (v27816 * v27816)));
                            uint2 v27842 = data0.Load2(min(((v27633 + 64u) + v27635), 0x7fffffc0u));
                            uint4 v27846 = data0.Load4(min(v27636, 0x7fffffc0u));
                            uint4 v27849 = data0.Load4(min(v27643, 0x7fffffc0u));
                            float v27855 = f16tof32(v27846.w) * v27680;
                            float v27858 = f16tof32((v27842.y >> 16u));
                            float v27863 = mad(saturate(v27837), f16tof32(v27849.w), f16tof32((v27849.w >> 16u)));
                            float v27864 = saturate(v27863);
                            float v27865 = 0.003921569f * float((v27842.x >> 24u));
                            float v27868 = saturate(mad((-v27855), v27855, 1.0f));
                            float v27871 = mad(v27865, v27686, v27660);
                            float v27872 = mad(v27865, v27685, v27661);
                            float v27873 = mad(v27865, v27687, v27665);
                            float v27874 = (v27836 * v27836) * (f16tof32(v27842.y) - v27858);
                            float v27877 = -v27864;
                            float v27879 = mad(v27874, mad(v27836, -2.0f, 3.0f), v27858);
                            float v27882 = v27864 * v27864;
                            float v27883 = mad(v27877, v27864, mad(v27877, v27864, 3.0f));
                            float v27884 = ((v27868 * v27868) * v27779) * saturate(mad(v27680, v27810, v27799.x));
                            float v27885 = mad(v27873, v27873, mad(v27872, v27872, (v27871 * v27871)));
                            float v27892 = saturate((v27879 * sqrt(v27839)));
                            float v27894 = mad((v27882 * v27882), v27883, mad(v27864, v27877, v27864));
                            float v27899 = mad((-(v27892 * v27892)), mad(v27892, -2.0f, 3.0f), 1.0f);
                            precise float v27900 = v27794 * rcp(((v27794 + v27589) + v27885));
                            float v27902 = select((v27794 == 0.0f), 0.0f, v27900);
                            float v27903 = ((v27884 * v27864) * v27894) * v27899;
                            v27987 = v27903;
                            v27988 = v27902;
                            v27990 = (v27807.x * v27988) * v27987;
                            v28302 = v27990;
                        }
                        uint v28306 = v27645.x & 511u;
                        uint v28310 = (v28306 << 4u) + ((dispatchWords.y >> 22u) & 12u);
                        float4 v28311 = asfloat(data3.Load4(v28310));
                        float v28316 = v28311.x * v28311.w;
                        float v28317 = v28311.y * v28311.w;
                        float v28318 = v28311.z * v28311.w;
                        v28320 = v28318;
                        v28321 = v28302;
                        v28322 = v28317;
                        v28323 = v28316;
                    }
                    else
                    {
                        v28320 = 0.0f;
                        v28321 = 0.0f;
                        v28322 = 0.0f;
                        v28323 = 0.0f;
                    }
                    bool v28324 = 0.0f < v28321;
                    float v28325 = 0.07957747f * v28321;
                    float v28327 = select(v28324, mad(v28325, v28323, v27623), v27623);
                    float v28329 = select(v28324, mad(v28325, v28322, v27622), v27622);
                    float v28331 = select(v28324, mad(v28325, v28320, v27621), v27621);
                    v28333 = v28331;
                    v28334 = v28329;
                    v28335 = v28327;
                }
                else
                {
                    v28333 = v27621;
                    v28334 = v27622;
                    v28335 = v27623;
                }
                uint v28337 = v27620 + 1u;
                if (or((v27624 == v27627), (v28337 >= 4096u))) break;
                uint v28341 = v27627 ^ v27624;
                v27620 = v28337;
                v27621 = v28333;
                v27622 = v28334;
                v27623 = v28335;
                v27624 = v28341;
            }
            v28345 = v28333;
            v28346 = v28334;
            v28347 = v28335;
        }
        uint v28348 = v27591 + 1u;
        if (v28348 == 8u) break;
        v27591 = v28348;
        v27592 = v28345;
        v27593 = v28346;
        v27594 = v28347;
    }
    result.v28352 = v28345;
    result.v28353 = v28346;
    result.v28354 = v28347;
    return result;
}

struct ShadeFarHitsResult
{
    uint v29126;
    float v29127, v29128;
};

ShadeFarHitsResult shadeFarHits(
    uint wave, uint4 dispatchWords, float4 v179, float exposure, float v527, float v528, bool inactive,
    bool v644, bool v645, uint lightingFlags, bool v761, uint recordDescriptor, bool useRecordBias,
    ByteAddressBuffer lightRecords, uint lightGridSize, uint v23547, float v23548, float v23549,
    float v23550, uint v23551, float v23552, float v23553, uint v23554, uint v23555, uint v23556,
    float v23557, float v23558, float v23559, uint v23560, uint v23561, uint v23562, uint v23563,
    float v23564, uint v23565, float v23566, float v23567, uint v23568, uint v23569, float v23570,
    uint v23571, uint v23572, uint v23573, uint v23574, uint v23575, uint v23576, uint v23577,
    uint v23578, uint v23579, uint v23580, float v23581, uint v23582, uint v23583, uint v23584,
    uint v23585, uint v23586, uint v23587, uint v23588, uint v23589, uint v23590, uint v23591,
    uint v23592, uint v23593, uint v23594, uint v23595, uint v23596, uint v23597, uint v23598,
    bool v23599, bool v23600)
{
    ShadeFarHitsResult result;
    float v23614 = select(v23599, v527, (v23557 - v179.x));
    float v23616 = select(v23599, v23552, (v23558 - v179.y));
    float v23617 = asfloat(v23547);
    float inv23617 = rcp(v23617);
    bool v23618 = 0.0f > v23617;
    float4 v23619 = constants0[145u];
    float4 v23621 = constants0[62u];
    uint4 v23624 = roots[2u];
    uint v23627 = (v23624.y >> 24u) & 12u;
    float v23629 = asfloat(probeData.Load((1820u + v23627)));
    float v23631 = v23619.z + v23553;
    float v23632 = select(v23599, v23570, v23631);
    float v23634 = select(v23599, v528, (v23631 * v23631));
    bool v23635 = select(v23618, v23599, true);
    uint v23660 = 600u + v23627;
    float2 v23661 = asfloat(probeData.Load2(v23660));
    float v23662 = v23661.x;
    float v23670 = v23614 - v23662;
    float v23663 = v23661.y;
    float v23669 = v23616 - v23663;
    float v23671 = mad(v23669, v23669, v23634);
    float v23672 = mad(v23670, v23670, v23671);
    float farRadius = sqrt(v23672);

    float v23763;
    uint v23764, v23765, v23766, v23767;
    float v23768;
    uint v23769;
    float v23770, v23771;
    uint v23772;
    if (v23635)
    {
        v23763 = v23553;
        v23764 = v23554;
        v23765 = v23555;
        v23766 = v23556;
        v23767 = v23563;
        v23768 = v23564;
        v23769 = v23565;
        v23770 = v23566;
        v23771 = v23567;
        v23772 = v23568;
    }
    else
    {
        float v23637 = -v23617;
        float v23639 = max(0.0f, v23553);
        precise float v23640 = v23639 * rcp(v23637);
        float v23642 = select((v23639 == 0.0f), 0.0f, v23640);
        uint v23644 = v23624.y & 12u;
        float2 v23646 = asfloat(params1.Load2((1772u + v23644)));
        float2 v23650 = asfloat(params1.Load2((1760u + v23644)));
        float v23654 = mad(v23650.x, mad(v23642, v23548, v23614), v23646.x);
        float v23655 = mad(v23650.y, mad(v23642, v23549, v23616), v23646.y);
        float4 v23656 = image32.SampleLevel(filter2, float2(v23654, v23655), 0.0f);
        float v23676 = ((farRadius - v23619.z) - v23621.x) * v23621.z;
        float v23677 = saturate(v23676);
        float v23679 = exposure * v23656.x;
        float v23680 = exposure * v23656.y;
        float v23681 = exposure * v23656.z;
        if (0.0f >= v23677)
        {
            uint v23757 = asuint(v23670);
            uint v23758 = asuint(v23677);
            uint v23759 = asuint(v23680);
            uint v23760 = asuint(v23681);
            v23763 = v23679;
            v23764 = v23759;
            v23765 = v23760;
            v23766 = v23758;
            v23767 = v23757;
            v23768 = v23564;
            v23769 = v23565;
            v23770 = v23566;
            v23771 = v23567;
            v23772 = v23568;
        }
        else
        {
            float v23683 = abs(v23548);
            float v23684 = abs(v23549);
            float v23685 = abs(v23617);
            bool v23688 = and((v23685 >= v23683), (v23685 >= v23684));
            bool v23689 = v23684 >= v23683;
            float v23691 = select(v23688, v23617, select(v23689, v23549, v23548));
            bool v23693 = v23549 < 0.0f;
            float v23694 = -v23549;
            float v23696 = select(v23689, select(v23693, v23637, v23617), v23694);
            float v23699 = rcp(abs((v23691 * 2.0f)));
            bool v23700 = v23617 < 0.0f;
            bool v23701 = v23548 < 0.0f;
            float v23705 = select(v23689, v23548, select(v23701, v23617, v23637));
            float v23706 = select(v23688, select(v23700, (-v23548), v23548), v23705);
            uint v23710 = select(v23689, select(v23693, 3u, 2u), select(v23701, 1u, 0u));
            uint v23711 = select(v23688, select(v23700, 5u, 4u), v23710);
            precise float v23712 = v23706 * v23699;
            precise float v23714 = select(v23688, v23694, v23696) * v23699;
            float v23716 = mad((v23712 + 1.5f), 2.0f, -3.0f);
            float v23717 = mad((v23714 + 1.5f), 2.0f, -3.0f);
            float v23718 = -v23716;
            float v23719 = -v23717;
            bool v23720 = v23711 == 1u;
            bool v23722 = v23711 == 2u;
            bool v23723 = v23711 == 3u;
            bool v23725 = v23711 == 4u;
            float v23727 = select(or(v23725, or(v23723, v23722)), v23716, select(v23720, -1.0f, 1.0f));
            bool v23728 = v23711 == 5u;
            float v23729 = select(v23728, v23718, v23727);
            float v23731 = select(v23723, -1.0f, select(v23722, 1.0f, v23719));
            float v23733 = select(v23722, v23717, select(v23720, v23716, v23718));
            float v23735 = select(v23725, 1.0f, select(v23723, v23719, v23733));
            float v23736 = select(v23728, -1.0f, v23735);
            float4 v23737 = cube26.SampleLevel(filter2, float3(v23729, v23731, v23736), 0.0f);
            uint v23741 = asuint(v23737.z);
            float4 v23742 = cube27.SampleLevel(filter2, float3(v23729, v23731, v23736), 0.0f);
            uint v23746 = asuint(v23742.z);
            float v23750 = mad(v23742.x, v23679, (exposure * v23737.x));
            uint v23751 = asuint(v23750);
            uint v23753 = asuint(mad(v23742.y, v23680, (exposure * v23737.y)));
            float v23754 = mad(v23742.z, v23681, (exposure * v23737.z));
            uint v23755 = asuint(v23754);
            v23763 = v23750;
            v23764 = v23753;
            v23765 = v23755;
            v23766 = v23751;
            v23767 = v23753;
            v23768 = v23754;
            v23769 = v23741;
            v23770 = v23742.x;
            v23771 = v23742.y;
            v23772 = v23746;
        }
    }

    float v24179;
    uint v24180, v24181, v24182, v24183;
    float v24184;
    uint v24185;
    float v24186, v24187;
    uint v24188, v24189, v24190, v24191, v24192, v24193;
    uint v24194, v24195, v24196, v24197, v24198;
    if (or(v23618, v23599))
    {
        v24179 = v23763;
        v24180 = v23764;
        v24181 = v23765;
        v24182 = v23766;
        v24183 = v23767;
        v24184 = v23768;
        v24185 = v23769;
        v24186 = v23770;
        v24187 = v23771;
        v24188 = v23772;
        v24189 = v23569;
        v24190 = v23571;
        v24191 = v23572;
        v24192 = v23573;
        v24193 = v23574;
        v24194 = v23575;
        v24195 = v23576;
        v24196 = v23577;
        v24197 = v23578;
        v24198 = v23579;
    }
    else
    {
        float v23777 = mad(v23550, v23550, mad(v23558, v23558, (v23557 * v23557)));
        float v23789 = ((farRadius - v23619.z) - v23621.x) * v23621.z;
        float v23791 = sqrt(v23777);

        float v23799;
        if (0.0f < saturate(v23789))
        {
            v23799 = 0.0f;
        }
        else
        {
            float v23796 = saturate((0.02f * (-100.0f + v23791)));
            v23799 = v23796;
        }

        float v24042;
        uint v24043, v24044;
        float v24045, v24046;
        uint v24047, v24048, v24049, v24050, v24051, v24052;
        uint v24053, v24054, v24055, v24056, v24057;
        if (0.0f >= v23799)
        {
            v24042 = 0.0f;
            v24043 = 0u;
            v24044 = 0u;
            v24045 = v23770;
            v24046 = v23771;
            v24047 = v23772;
            v24048 = v23569;
            v24049 = v23571;
            v24050 = v23572;
            v24051 = v23573;
            v24052 = v23574;
            v24053 = v23575;
            v24054 = v23576;
            v24055 = v23577;
            v24056 = v23578;
            v24057 = v23579;
        }
        else
        {
            uint4 v23802 = asuint(constants0[173u]);
            float4 v23804 = constants0[174u];
            float v23806 = float(v23802.w);
            float v23807 = rcp(v23806);
            float v23809 = v23804.x * mad(v23807, 0.5f, 1.0f);
            bool v23814 = or((abs(v23558) > v23809), (abs(v23557) > v23809));

            float v24019, v24020, v24021, v24022, v24023;
            uint v24024, v24025, v24026, v24027, v24028, v24029;
            uint v24030, v24031, v24032, v24033, v24034;
            if (v23814)
            {
                v24019 = 0.0f;
                v24020 = 0.0f;
                v24021 = 0.0f;
                v24022 = v23770;
                v24023 = v23771;
                v24024 = v23772;
                v24025 = v23569;
                v24026 = v23571;
                v24027 = v23572;
                v24028 = v23573;
                v24029 = v23574;
                v24030 = v23575;
                v24031 = v23576;
                v24032 = v23577;
                v24033 = v23578;
                v24034 = v23579;
            }
            else
            {
                uint v23816 = asuint(v23806);
                uint v23817 = asuint(v23807);

                uint v23850;
                if ((((v23816 >> 23u) & 255u) - 1u) <= 250u)
                {
                    uint v23823 = (v23816 & 0x007fffffu) | 0x00800000u;
                    uint v23826 = v23823 * ((v23817 & 0x007fffffu) | 0x00800000u);
                    float v23831 = asfloat((v23817 & 0x7fffffffu)) * asfloat((v23816 & 0x7f800000u));
                    float v23834 = float(int(v23826)) * (v23831 * 1.1920929e-07f);
                    uint v23837 = v23817 - uint(int(round(v23834)));
                    uint v23840 = v23823 * ((v23837 & 0x007fffffu) | 0x00800000u);
                    uint v23841 = v23840 << 1u;
                    uint v23845 = v23837 - select((int(v23841) > int(v23823)), 1u, 0u);
                    uint v23847 = select((int(v23841) < int((0u - v23823))), 1u, 0u);
                    uint v23848 = v23845 + v23847;
                    v23850 = v23848;
                }
                else
                {
                    v23850 = v23817;
                }
                float v23853 = rcp(v23804.x);
                uint v23856 = uint((4294966784.0f * asfloat(v23850)));
                float v23857 = mad(v23806, mad(v23614, v23853, 1.0f), -0.5f);
                float v23863 = mad(v23806, mad(v23616, v23853, 1.0f), -0.5f);
                uint v23864 = highProduct(v23856, ((0u - v23802.w) * v23856));
                uint v23866 = WaveReadLaneFirst(uint(int(v23857)));
                uint v23867 = v23856 + v23864;
                float v23871 = frac(v23863);
                float v23873 = select((v23871 >= 1.0f), 0.99999994f, v23871);
                uint v23877 = v23866 - (highProduct(v23866, v23867) * v23802.w);
                uint v23878 = WaveReadLaneFirst(uint(int(v23863)));
                uint v23883 = select((v23802.w <= v23877), (v23877 - v23802.w), v23877);
                uint v23889 = select((v23802.w <= v23883), (v23883 - v23802.w), v23883);
                uint v23890 = v23878 - (highProduct(v23878, v23867) * v23802.w);
                uint4 v23891 = asuint(constants0[177u]);
                uint v23897 = select((v23802.w <= v23890), (v23890 - v23802.w), v23890);
                float v23901 = rcp(((abs(v23548) + v23617) + abs(v23549)));
                uint v23902 = select((v23802.w <= v23897), (v23897 - v23802.w), v23897);
                uint v23903 = v23866 + 1u;
                uint v23907 = v23903 - (highProduct(v23903, v23867) * v23802.w);
                float v23910 = mad(((v23548 - v23549) * 0.5f), v23901, 0.5f);
                uint v23911 = select((v23802.w <= v23907), (v23907 - v23802.w), v23907);
                float v23912 = float(v23891.x);
                float v23914 = mad(((v23549 + v23548) * 0.5f), v23901, 0.5f);
                uint v23917 = select((v23802.w <= v23911), (v23911 - v23802.w), v23911);
                uint v23918 = v23878 + 1u;
                float v23919 = v23910 * v23912;
                float v23923 = -0.5f + v23912;
                float v23924 = v23914 * v23912;
                float v23926 = rcp(float((v23891.x * v23802.w)));
                uint v23927 = v23918 - (highProduct(v23918, v23867) * v23802.w);
                float v23931 = max(min(v23919, 0.5f), min(max(v23919, 0.5f), v23923));
                float v23935 = max(min(v23924, 0.5f), min(max(v23924, 0.5f), v23923));
                uint v23940 = select((v23802.w <= v23927), (v23927 - v23802.w), v23927);
                float v23941 = mad(v23912, float(int(v23889)), v23935);
                float v23942 = mad(v23912, float(int(v23902)), v23931);
                float v23945 = mad(v23912, float(int(v23917)), v23935);
                uint v23946 = select((v23802.w <= v23940), (v23940 - v23802.w), v23940);
                precise float v23947 = v23941 * v23926;
                float v23949 = select((v23941 == 0.0f), 0.0f, v23947);
                precise float v23951 = v23942 * v23926;
                float v23953 = select((v23942 == 0.0f), 0.0f, v23951);
                float v23954 = mad(v23912, float(int(v23946)), v23931);
                float4 v23955 = image19.SampleLevel(filter2, float2(v23949, v23953), 0.0f);
                precise float v23959 = v23945 * v23926;
                float v23961 = select((v23945 == 0.0f), 0.0f, v23959);
                precise float v23962 = v23954 * v23926;
                float v23964 = select((v23954 == 0.0f), 0.0f, v23962);
                float4 v23965 = image19.SampleLevel(filter2, float2(v23961, v23953), 0.0f);
                uint v23969 = asuint(v23965.z);
                float4 v23970 = image19.SampleLevel(filter2, float2(v23949, v23964), 0.0f);
                uint v23972 = asuint(v23970.x);
                uint v23974 = asuint(v23970.y);
                uint v23976 = asuint(v23970.z);
                float4 v23977 = image19.SampleLevel(filter2, float2(v23961, v23964), 0.0f);
                uint v23979 = asuint(v23977.x);
                uint v23981 = asuint(v23977.y);
                uint v23983 = asuint(v23977.z);
                float v23984 = frac(v23857);
                float v23986 = select((v23984 >= 1.0f), 0.99999994f, v23984);
                float v23987 = 1.0f - v23873;
                float v23993 = 1.0f - v23986;
                uint v23994 = asuint(v23993);
                float v23995 = v23987 * v23993;
                uint v23996 = asuint(v23995);
                float v23997 = v23987 * v23986;
                uint v23998 = asuint(v23997);
                float v23999 = v23873 * v23986;
                float v24003 = v23993 * v23873;
                float v24007 = mad(v23970.y, v24003, mad(v23965.y, v23997, (v23955.y * v23995)));
                float v24008 = mad(v23970.x, v24003, mad(v23965.x, v23997, (v23955.x * v23995)));
                float v24009 = mad(v23970.z, v24003, mad(v23965.z, v23997, (v23955.z * v23995)));
                float v24010 = mad(v23977.y, v23999, v24007);
                uint v24011 = asuint(v24010);
                float v24014 = exposure * v24010;
                float v24015 = exposure * mad(v23977.x, v23999, v24008);
                float v24016 = exposure * mad(v23977.z, v23999, v24009);
                v24019 = v24014;
                v24020 = v24015;
                v24021 = v24016;
                v24022 = v23965.x;
                v24023 = v23965.y;
                v24024 = v23969;
                v24025 = v23998;
                v24026 = v23972;
                v24027 = v23974;
                v24028 = v23976;
                v24029 = v23979;
                v24030 = v23981;
                v24031 = v23983;
                v24032 = v23994;
                v24033 = v23996;
                v24034 = v24011;
            }
            uint v24036 = asuint((v24020 * v23799));
            uint v24038 = asuint((v24019 * v23799));
            float v24039 = v24021 * v23799;
            v24042 = v24039;
            v24043 = v24038;
            v24044 = v24036;
            v24045 = v24022;
            v24046 = v24023;
            v24047 = v24024;
            v24048 = v24025;
            v24049 = v24026;
            v24050 = v24027;
            v24051 = v24028;
            v24052 = v24029;
            v24053 = v24030;
            v24054 = v24031;
            v24055 = v24032;
            v24056 = v24033;
            v24057 = v24034;
        }
        float v24058 = asfloat(v24044);
        float v24060 = asfloat(v24043);
        bool v24064 = and((0.0f == v24042), and((0.0f == v24060), (0.0f == v24058)));
        float v24065 = select(v24064, 0.0f, v23799);

        float v24145;
        uint v24146, v24147;
        float v24148, v24149;
        uint v24150;
        if (1.0f > v24065)
        {
            float v24069 = abs(v23548);
            float v24070 = abs(v23549);
            float v24071 = abs(v23617);
            bool v24074 = and((v24071 >= v24069), (v24071 >= v24070));
            bool v24075 = v24070 >= v24069;
            float v24077 = select(v24074, v23617, select(v24075, v23549, v23548));
            bool v24079 = v23549 < 0.0f;
            float v24080 = -v23549;
            float v24081 = -v23617;
            float v24083 = select(v24075, select(v24079, v24081, v23617), v24080);
            float v24086 = rcp(abs((v24077 * 2.0f)));
            bool v24087 = v23617 < 0.0f;
            bool v24088 = v23548 < 0.0f;
            float v24092 = select(v24075, v23548, select(v24088, v23617, v24081));
            float v24093 = select(v24074, select(v24087, (-v23548), v23548), v24092);
            float v24097 = select(v24075, select(v24079, 3.0f, 2.0f), select(v24088, 1.0f, 0.0f));
            float v24098 = select(v24074, select(v24087, 5.0f, 4.0f), v24097);
            uint v24099 = asuint(v24098);
            float v24100 = 1.0f - v24065;
            precise float v24101 = v24093 * v24086;
            float v24102 = v24101 + 1.5f;
            precise float v24103 = select(v24074, v24080, v24083) * v24086;
            float v24105 = mad(v24102, 2.0f, -3.0f);
            float v24106 = mad((v24103 + 1.5f), 2.0f, -3.0f);
            float v24107 = -v24105;
            float v24108 = -v24106;
            uint v24109 = uint(v24098);
            bool v24110 = v24109 == 1u;
            bool v24112 = v24109 == 2u;
            bool v24113 = v24109 == 3u;
            bool v24115 = v24109 == 4u;
            float v24117 = select(or(v24115, or(v24113, v24112)), v24105, select(v24110, -1.0f, 1.0f));
            bool v24118 = v24109 == 5u;
            float v24121 = select(v24113, -1.0f, select(v24112, 1.0f, v24108));
            float v24123 = select(v24112, v24106, select(v24110, v24105, v24107));
            float v24125 = select(v24115, 1.0f, select(v24113, v24108, v24123));
            float v24126 = select(v24118, -1.0f, v24125);
            float4 v24127 = cube33.SampleLevel(filter2, float3(select(v24118, v24107, v24117), v24121, v24126), 0.0f);
            uint v24140 = asuint(mad(exposure, (v24127.x * v24100), v24058));
            uint v24142 = asuint(mad(exposure, (v24127.y * v24100), v24060));
            float v24143 = mad(exposure, (v24127.z * v24100), v24042);
            v24145 = v24143;
            v24146 = v24142;
            v24147 = v24140;
            v24148 = v24127.z;
            v24149 = v24102;
            v24150 = v24099;
        }
        else
        {
            v24145 = v24042;
            v24146 = v24043;
            v24147 = v24044;
            v24148 = v24045;
            v24149 = v24046;
            v24150 = v24047;
        }
        float3 v24153 = asfloat(probeData.Load3((1824u + v23627)));
        float v24156 = rcp(v24153.x);
        uint v24157 = asuint(v24156);
        uint v24158 = 0x7fffffffu & v24157;
        float v24161 = asfloat(select(isinf(v24156), v24158, v24157));
        float v24164 = select((v23791 == 0.0f), 0.0f, (v24161 * v23791));
        float v24166 = mad(saturate(v24164), (1.0f - v23629), v23629);
        float v24172 = v24153.z * (v24166 * asfloat(v24147));
        uint v24174 = asuint((v24153.z * (v24166 * asfloat(v24146))));
        uint v24176 = asuint((v24153.z * (v24166 * v24145)));
        v24179 = v24172;
        v24180 = v24174;
        v24181 = v24176;
        v24182 = v24146;
        v24183 = v24147;
        v24184 = v24166;
        v24185 = v24158;
        v24186 = v24148;
        v24187 = v24149;
        v24188 = v24150;
        v24189 = v24048;
        v24190 = v24049;
        v24191 = v24050;
        v24192 = v24051;
        v24193 = v24052;
        v24194 = v24053;
        v24195 = v24054;
        v24196 = v24055;
        v24197 = v24056;
        v24198 = v24057;
    }

    float v28573;
    uint v28574, v28575, v28576;
    float v28577, v28578;
    if ((lightingFlags & 0x00400020u) == 0u)
    {
        v28573 = v24179;
        v28574 = v24180;
        v28575 = v24181;
        v28576 = v24185;
        v28577 = v24186;
        v28578 = v24187;
    }
    else
    {
        float v24204 = asfloat(v23562);
        bool v24206 = 0.0f < v23617;
        uint v24208 = select(v23599, v24185, 0u);
        float v24209 = v23619.w + v23619.w;
        float v24211 = select(v23599, asfloat(v24182), v24209);
        float v24214 = select(v23599, v24186, 1.0f);
        float v24215 = select(v23599, v24187, 1.0f);
        precise float v24218 = ((v179.z + v24204) - v23550) * select(or(v24206, v23618), inv23617, 0.0f);
        float v24220 = select(v23599, v24204, max(0.0001f, v24218));

        float v27258;
        uint v27259;
        float v27260, v27261, v27262, v27263;
        if ((lightingFlags & 32u) == 0u)
        {
            v27258 = 1.0f;
            v27259 = v24208;
            v27260 = v24214;
            v27261 = v24215;
            v27262 = 0.0f;
            v27263 = 0.0f;
        }
        else
        {
            float v24225 = mad(v23550, v23550, mad(v23557, v23557, (v23558 * v23558)));
            float4 v24227 = constants0[183u];
            float v24235 = saturate(mad(sqrt(v24225), v24227.z, v24227.w));
            float v24236 = v24235 * saturate(mad(v24209, v24227.x, v24227.y));
            float v24237 = select(v23599, asfloat(v24183), v24236);
            bool v24238 = 0.0f == v24237;
            bool v24239 = and(v645, v644);
            bool v24242 = or(v24238, or(and(v23618, v24239), v23599));
            uint v24249 = uint(anyInProbe(wave, 136u, (!v24242)));

            float v27235;
            uint v27236;
            float v27237, v27238, v27239, v27240;
            if (v24249 == 0u)
            {
                v27235 = 1.0f;
                v27236 = v24208;
                v27237 = v24214;
                v27238 = v24215;
                v27239 = 0.0f;
                v27240 = 0.0f;
            }
            else
            {
                bool v24252 = or(v24239, v23599);

                float v24268, v24269, v24270, v24271;
                if (or(v24238, v24252))
                {
                    bool v24258 = or(v24238, select(v23618, v24252, v23599));
                    float v24259 = select(v24258, v24214, v24211);
                    float v24262 = select(v24258, asfloat(v24193), mad(v24220, v23617, v23550));
                    float v24264 = select(v24258, v23558, mad(v24220, v23549, v23558));
                    float v24266 = select(v24258, v23557, mad(v24220, v23548, v23557));
                    v24268 = v24266;
                    v24269 = v24264;
                    v24270 = v24259;
                    v24271 = v24262;
                }
                else
                {
                    float v24255 = select(v23618, v24220, v24211);
                    v24268 = v23557;
                    v24269 = v23558;
                    v24270 = v24255;
                    v24271 = v23550;
                }
                uint v24272 = asuint(v24211);
                bool v24276 = or(v24238, select(v23618, v24252, v23599));
                bool v24277 = !v24276;
                float v24280 = v23621.x + v23619.z;
                float v24281 = asfloat(select(v23599, v24188, 0u));
                float v24283 = mad(v23617, v23617, mad(v23548, v23548, (v23549 * v23549)));
                float v24284 = select(v24276, asfloat(v24191), v24283);
                float v24285 = 4.0f * v24284;
                float v24287 = select(v24276, asfloat(v24192), v24285);
                float2 v24289 = asfloat(probeData.Load2((600u + v23627)));
                float v24293 = v23616 - v24289.y;
                float v24294 = select(v23599, v24184, 1.0f);
                float v24295 = v23614 - v24289.x;
                float v24299 = mad(v24295, v24295, mad(v24293, v24293, v23634));
                float v24304 = mad(v23632, v23617, mad(v24295, v23548, (v24293 * v23549)));
                float v24305 = v24304 * 2.0f;
                float v24309 = mad(v24305, v24305, (-(v24285 * mad((-v24280), v24280, v24299))));
                float v24310 = asfloat(select(v23599, v24189, 0u));
                float v24313 = select(v24276, v24215, ((farRadius - v23619.z) - v23621.x));
                float v24316 = saturate((v24313 * v23621.z));
                bool v24317 = or((0.0f == v24284), v24276);
                bool v24318 = or((0.0f > select(v24276, v24310, v24309)), v24317);
                float v24319 = sqrt(v24309);
                float v24323 = rcp((v24284 + v24284));
                float v24325 = (-v24305) - v24319;
                float v24326 = v24319 - v24305;
                precise float v24327 = v24325 * v24323;
                float v24330 = select(v24318, select(v24276, v24281, -1.0f), select((v24325 == 0.0f), 0.0f, v24327));
                precise float v24331 = v24326 * v24323;
                float v24334 = select(v24318, select(v24276, asfloat(v24208), -1.0f), select((v24326 == 0.0f), 0.0f, v24331));

                float v24347;
                uint v24348;
                if (and((0.0f >= v24316), v24277))
                {
                    float v24345 = max(v24330, v24334);
                    v24347 = v24345;
                    v24348 = v24272;
                }
                else
                {
                    float v24338 = min(v24330, v24334);
                    uint v24341 = select((0.0f > v24338), v24272, asuint(v24338));
                    uint v24342 = select(v24276, v24208, v24341);
                    float v24343 = select(v24276, v24294, 0.0f);
                    v24347 = v24343;
                    v24348 = v24342;
                }
                bool v24349 = 0.0f < v24316;
                uint v24353 = select(v24276, v24348, 0u);
                float v24354 = select(v24276, v24347, 1.0f);
                float v24355 = select(v24349, min(asfloat(v24348), v24270), 0.0f);
                float v24356 = select(v24276, v23632, v24355);
                float v24359 = select(v24276, asfloat(v24190), min(select(v24349, v24270, v24347), v24270));
                float v24360 = select(v24276, v24281, 0.0f);
                float v24361 = select(v24276, v24270, 1.0f);
                float v24362 = select(v24276, v24215, 1.0f);
                bool v24363 = v24356 < v24359;
                bool v24364 = select(v24363, v24242, true);
                if (!anyInProbe(wave, 140u, (!v24364)))
                {
                    v27235 = v24354;
                    v27236 = v24353;
                    v27237 = v24361;
                    v27238 = v24362;
                    v27239 = v24360;
                    v27240 = 0.0f;
                }
                else
                {
                    ApplyFarVolumesResult applyFarVolumesResult = applyFarVolumes(
                        wave, v179, exposure, recordDescriptor, useRecordBias, lightRecords, v23548, v23549, v23580, v23581, v23582,
                        v23583, v23584, v23585, v23586, v23587, v23588, v23589, v23590, v23591, v23592, v23593,
                        v23594, v23595, v23596, v23597, v23598, v23617, v23619, v23621, v23624, v23627, v24194,
                        v24195, v24196, v24197, v24198, v24236, v24237, v24268, v24269, v24271, v24276, v24277,
                        v24284, v24287, v24289, v24310, v24317, v24323, v24353, v24354, v24356, v24359, v24360,
                        v24361, v24362, v24363, v24364);
                    v27235 = applyFarVolumesResult.v27235;
                    v27236 = applyFarVolumesResult.v27236;
                    v27237 = applyFarVolumesResult.v27237;
                    v27238 = applyFarVolumesResult.v27238;
                    v27239 = applyFarVolumesResult.v27239;
                    v27240 = applyFarVolumesResult.v27240;
                }
            }
            if (and((10000.0f <= v24211), v23600))
            {
                v27258 = v27235;
                v27259 = v27236;
                v27260 = v27237;
                v27261 = v27238;
                v27262 = v27239;
                v27263 = v27240;
            }
            else
            {
                float4 v27244 = constants0[161u];
                float v27249 = max(0.05f, saturate(mad(v24209, v27244.x, v27244.y)));
                float v27251 = select(v23599, v27238, (v27249 * v27238));
                float v27253 = select(v23599, v27237, (v27249 * v27237));
                float v27254 = v27249 * v27235;
                v27258 = v27254;
                v27259 = v27236;
                v27260 = v27253;
                v27261 = v27251;
                v27262 = v27239;
                v27263 = v27240;
            }
        }
        bool v27266 = and(v645, v644);
        bool v27268 = and((((lightingFlags >> 22u) & 1u) == 1u), or(v23618, v27266));
        bool v27269 = select(v27268, v23599, true);

        float v28435, v28436, v28437, v28438, v28439, v28440;
        if (v27269)
        {
            v28435 = 0.0f;
            v28436 = 0.0f;
            v28437 = 1.0f;
            v28438 = 1.0f;
            v28439 = 1.0f;
            v28440 = 0.0f;
        }
        else
        {
            bool v27271 = !v27266;
            bool v27272 = and(v23618, v27271);

            float v27280, v27281;
            if (v27272)
            {
                float v27278 = max(0.0001f, (v24211 - v24220));
                v27280 = v27278;
                v27281 = v24220;
            }
            else
            {
                float v27275 = select(v24206, min(v24211, v24220), v24211);
                v27280 = v27275;
                v27281 = 0.0f;
            }
            float v27282 = v27281 * v23617;
            float v27283 = mad(v27281, v23548, v23614);
            float v27284 = mad(v27281, v23549, v23616);
            uint4 v27285 = asuint(constants0[115u]);
            uint4 v27290 = asuint(constants0[116u]);

            uint v27400, v27401, v27402, v27403, v27404, v27405;
            if ((v27285.w & 8u) == 0u)
            {
                v27400 = v27285.z;
                v27401 = v27285.y;
                v27402 = v27285.x;
                v27403 = v27290.y;
                v27404 = v27290.z;
                v27405 = v27290.x;
            }
            else
            {
                float4 v27297 = constants4[0u];
                float4 v27302 = constants4[1u];
                float v27308 = v27283 - v27302.x;
                float v27310 = v27283 - v27297.x;
                precise float v27314 = v27308 * rcp(v27302.z);
                float v27316 = select((v27308 == 0.0f), 0.0f, v27314);
                float v27319 = mad((-(v27284 - v27302.y)), rcp(v27302.w), 1.0f);
                precise float v27320 = v27310 * rcp(v27297.z);
                float v27322 = select((v27310 == 0.0f), 0.0f, v27320);
                float v27324 = mad((-(v27284 - v27297.y)), rcp(v27297.w), 1.0f);
                float4 v27325 = image30.SampleLevel(filter2, float2(v27316, v27319), 0.0f);
                float4 v27330 = image29.SampleLevel(filter2, float2(v27322, v27324), 0.0f);
                float4 v27335 = image31.SampleLevel(filter2, float2(v27316, v27319), 0.0f);
                float4 v27340 = image28.SampleLevel(filter2, float2(v27322, v27324), 0.0f);
                float v27353 = abs((mad(-0.5f, v27302.z, v27283) - v27302.x));
                precise float v27354 = v27353 * rcp((v27302.z * 0.5f));
                float v27357 = saturate(select((v27353 == 0.0f), 0.0f, v27354));
                float v27358 = abs((mad(-0.5f, v27302.w, v27284) - v27302.y));
                precise float v27359 = v27358 * rcp((v27302.w * 0.5f));
                float v27362 = saturate(select((v27358 == 0.0f), 0.0f, v27359));
                float v27366 = saturate((5.0000005f * (-0.8f + max(v27357, v27362))));
                float v27369 = (v27366 * v27366) * mad(-2.0f, v27366, 3.0f);
                float v27380 = mad(v27369, (v27330.w - v27325.w), v27325.w);
                float v27383 = mad(v27369, (v27340.w - v27335.w), v27335.w);
                float v27386 = mad(v27369, (v27330.x - v27325.x), v27325.x) * v27380;
                uint v27387 = asuint(v27386);
                float v27388 = mad(v27369, (v27330.z - v27325.z), v27325.z) * v27380;
                uint v27389 = asuint(v27388);
                float v27390 = mad(v27369, (v27330.y - v27325.y), v27325.y) * v27380;
                uint v27391 = asuint(v27390);
                float v27392 = mad(v27369, (v27340.x - v27335.x), v27335.x) * v27383;
                uint v27393 = asuint(v27392);
                float v27394 = mad(v27369, (v27340.y - v27335.y), v27335.y) * v27383;
                uint v27395 = asuint(v27394);
                float v27396 = mad(v27369, (v27340.z - v27335.z), v27335.z) * v27383;
                uint v27397 = asuint(v27396);
                v27400 = v27389;
                v27401 = v27391;
                v27402 = v27387;
                v27403 = v27395;
                v27404 = v27397;
                v27405 = v27393;
            }

            uint v27435, v27436, v27437, v27438, v27439, v27440;
            if ((v27285.w & 40u) != 40u)
            {
                v27435 = v27400;
                v27436 = v27401;
                v27437 = v27402;
                v27438 = v27403;
                v27439 = v27404;
                v27440 = v27405;
            }
            else
            {
                uint v27412 = asuint((asfloat(v27285.x) * asfloat(v27402)));
                uint v27416 = asuint((asfloat(v27285.y) * asfloat(v27401)));
                uint v27420 = asuint((asfloat(v27285.z) * asfloat(v27400)));
                uint v27424 = asuint((asfloat(v27290.x) * asfloat(v27405)));
                uint v27428 = asuint((asfloat(v27290.y) * asfloat(v27403)));
                uint v27432 = asuint((asfloat(v27290.z) * asfloat(v27404)));
                v27435 = v27420;
                v27436 = v27416;
                v27437 = v27412;
                v27438 = v27428;
                v27439 = v27432;
                v27440 = v27424;
            }

            uint v27479, v27480, v27481, v27482, v27483, v27484;
            if ((v27285.w & 16u) == 0u)
            {
                v27479 = v27435;
                v27480 = v27436;
                v27481 = v27437;
                v27482 = v27438;
                v27483 = v27439;
                v27484 = v27440;
            }
            else
            {
                float4 v27444 = constants0[112u];
                float4 v27449 = constants0[113u];
                float v27453 = asfloat(v27437);
                float v27455 = asfloat(v27436);
                float v27457 = asfloat(v27435);
                float v27459 = asfloat(v27440);
                float v27461 = asfloat(v27438);
                float v27463 = asfloat(v27439);
                uint v27466 = asuint(mad(v27444.w, (v27444.x - v27453), v27453));
                uint v27468 = asuint(mad(v27444.w, (v27444.y - v27455), v27455));
                uint v27470 = asuint(mad(v27444.w, (v27444.z - v27457), v27457));
                uint v27472 = asuint(mad(v27444.w, (v27449.x - v27459), v27459));
                uint v27474 = asuint(mad(v27444.w, (v27449.y - v27461), v27461));
                uint v27476 = asuint(mad(v27444.w, (v27449.z - v27463), v27463));
                v27479 = v27470;
                v27480 = v27468;
                v27481 = v27466;
                v27482 = v27474;
                v27483 = v27476;
                v27484 = v27472;
            }
            float v27485 = v27282 + v23550;
            float v27487 = asfloat(v27481);
            float v27488 = max(asfloat(v27484), v27487);
            float v27490 = asfloat(v27480);
            float v27491 = max(asfloat(v27482), v27490);
            float v27493 = asfloat(v27479);
            float v27494 = max(asfloat(v27483), v27493);
            float v27495 = v179.x + v27283;
            float v27496 = v179.y + v27284;

            float v28357, v28358, v28359;
            if (v27272)
            {
                v28357 = 0.0f;
                v28358 = 0.0f;
                v28359 = 0.0f;
            }
            else
            {
                float3 v27499 = asfloat(probeData.Load3((1756u + v23627)));
                float3 v27504 = asfloat(probeData.Load3((1784u + v23627)));
                float v27507 = v27495 - v27499.x;
                float v27509 = v27496 - v27499.y;
                float v27511 = v27485 - v27499.z;
                float v27520 = max(asfloat((0x7fffffffu & asuint(v27507))), asfloat((0x7fffffffu & asuint(v27509))));
                float v27521 = max(v27520, asfloat((0x7fffffffu & asuint(v27511))));
                float v27526 = mad(v27485, v27485, mad(v27495, v27495, (v27496 * v27496)));
                uint v27527 = uint(log2((v27504.z * v27521)));
                float v27531 = (0.03125f * v27504.x) * float((1u << (v27527 & 31u)));

                uint v27565;
                if (6u > v27527)
                {
                    float v27535 = rcp(v27531);
                    precise float v27536 = v27507 * v27535;
                    precise float v27539 = v27509 * v27535;
                    precise float v27542 = v27511 * v27535;
                    float v27545 = mad(select((v27507 == 0.0f), 0.0f, v27536), 0.5f, 0.5f);
                    float v27546 = mad(select((v27509 == 0.0f), 0.0f, v27539), 0.5f, 0.5f);
                    float v27547 = mad(select((v27511 == 0.0f), 0.0f, v27542), 0.5f, 0.5f);
                    float v27551 = float(int(lightGridSize));
                    uint v27559 = (lightGridSize * v27527) + uint((v27551 * v27545));
                    uint v27561 = (v27559 * lightGridSize) + uint((v27551 * v27546));
                    uint v27563 = (v27561 * lightGridSize) + uint((v27551 * v27547));
                    v27565 = v27563;
                }
                else
                {
                    v27565 = 0xffffffffu;
                }
                bool v27566 = 0xffffffffu != v27565;
                uint v27568 = select(v27566, (v27565 << 3u), 0xffffffffu);

                uint v27581, v27582, v27583;
                if (v27566)
                {
                    float4 v27572 = values10[min(v27568, 0x07ffffffu)];
                    uint v27574 = asuint(v27572.x);
                    uint v27576 = 255u & v27574;
                    uint v27577 = 0xffffff00u & v27574;
                    uint v27579 = select((0u != (0xffffff7fu & v27574)), 1u, 0u);
                    v27581 = v27577;
                    v27582 = v27576;
                    v27583 = v27579;
                }
                else
                {
                    v27581 = 0u;
                    v27582 = 0u;
                    v27583 = 0u;
                }

                float v28352, v28353, v28354;
                if (0u != v27583)
                {
                    ScanEnvironmentLightsResult scanEnvironmentLightsResult = scanEnvironmentLights(
                        wave, dispatchWords, v27485, v27495, v27496, v27526, v27568, v27581, v27582);
                    v28352 = scanEnvironmentLightsResult.v28352;
                    v28353 = scanEnvironmentLightsResult.v28353;
                    v28354 = scanEnvironmentLightsResult.v28354;
                }
                else
                {
                    v28352 = 0.0f;
                    v28353 = 0.0f;
                    v28354 = 0.0f;
                }
                v28357 = v28352;
                v28358 = v28353;
                v28359 = v28354;
            }
            float v28361 = min(150.0f, v27280);
            precise float v28370 = v27487 * rcp(v27488);
            float v28373 = exp2(((-1.442695f * v27491) * v28361));
            precise float v28374 = v27493 * rcp(v27494);
            float v28377 = exp2(((-1.442695f * v27488) * v28361));
            float v28378 = select((v27493 == 0.0f), 0.0f, v28374) * v28357;
            float v28379 = exp2(((-1.442695f * v27494) * v28361));
            precise float v28380 = v27490 * rcp(v27491);
            float v28383 = select((v27487 == 0.0f), 0.0f, v28370) * v28359;
            precise float v28384 = 1.0f - v28373;
            precise float v28386 = 1.0f - v28377;
            float v28388 = select((v27490 == 0.0f), 0.0f, v28380) * v28358;
            precise float v28389 = 1.0f - v28379;
            float v28391 = v28383 * saturate(v28386);
            float v28392 = v28388 * saturate(v28384);
            float v28393 = v28378 * saturate(v28389);

            float v28418, v28419, v28420;
            if (or(v23618, v27271))
            {
                v28418 = v28379;
                v28419 = v28373;
                v28420 = v28377;
            }
            else
            {
                float v28396 = v23617 * -1.0f;
                float v28399 = mad(-1.3225f, mad((-v28396), v28396, 1.0f), 1.0f);
                float v28404 = mad(-1.15f, v23617, (mad(1.15f, v28396, sqrt(v28399)) * -1.0f));
                bool v28407 = abs(select((0.0f <= v28399), v28404, 0.0f)) > 0.0f;
                float v28408 = select(v28407, 1.0f, 0.0f);
                precise float v28409 = v28408 * v28377;
                bool v28410 = v28408 == 0.0f;
                float v28411 = select(v28410, 0.0f, v28409);
                precise float v28412 = v28408 * v28373;
                float v28413 = select(v28410, 0.0f, v28412);
                precise float v28414 = v28408 * v28379;
                float v28415 = select(v28410, 0.0f, v28414);
                v28418 = v28415;
                v28419 = v28413;
                v28420 = v28411;
            }
            if (v27266)
            {
                v28435 = v28393;
                v28436 = v28392;
                v28437 = v28418;
                v28438 = v28419;
                v28439 = v28420;
                v28440 = v28391;
            }
            else
            {
                float v28424 = 1.0f - max(0.0001f, (-v23617));
                float v28425 = v28424 * v28424;
                float v28428 = mad(((v28425 * v28425) * v28424), -0.98f, 0.98f);
                float v28429 = v28428 * v28391;
                float v28430 = v28428 * v28392;
                float v28431 = v28428 * v28393;
                v28435 = v28431;
                v28436 = v28430;
                v28437 = v28418;
                v28438 = v28419;
                v28439 = v28420;
                v28440 = v28429;
            }
        }
        float v28445 = asfloat(v27259);
        float v28448 = select(v23599, v28445, mad(v28435, v27258, v28445));
        precise float v28450 = v28438 * v27260;
        bool v28452 = and(v645, and(v644, (!inactive)));
        float v28453 = select(v28452, mad(v28438, v27262, v28436), mad(v28436, v27260, v27262));
        precise float v28454 = v28439 * v27261;
        float v28456 = select(and(v23600, v28452), mad(v28437, v28445, v28435), v28448);
        float v28457 = select(v28452, mad(v28439, v27263, v28440), mad(v28440, v27261, v27263));
        precise float v28458 = v28437 * v27258;

        float v28555, v28556, v28557, v28558, v28559, v28560;
        float v28561, v28562;
        if (v23635)
        {
            v28555 = v28457;
            v28556 = v28454;
            v28557 = v28450;
            v28558 = v28453;
            v28559 = v28458;
            v28560 = v28456;
            v28561 = v27260;
            v28562 = v27261;
        }
        else
        {
            float v28471 = ((farRadius - v23619.z) - v23621.x) * v23621.z;
            if (0.0f >= saturate(v28471))
            {
                v28555 = v28457;
                v28556 = v28454;
                v28557 = v28450;
                v28558 = v28453;
                v28559 = v28458;
                v28560 = v28456;
                v28561 = v27260;
                v28562 = v27261;
            }
            else
            {
                float v28475 = abs(v23548);
                float v28476 = abs(v23549);
                float v28477 = abs(v23617);
                bool v28480 = and((v28477 >= v28475), (v28477 >= v28476));
                bool v28481 = v28476 >= v28475;
                float v28483 = select(v28480, v23617, select(v28481, v23549, v23548));
                bool v28485 = v23549 < 0.0f;
                float v28486 = -v23549;
                float v28487 = -v23617;
                float v28489 = select(v28481, select(v28485, v28487, v23617), v28486);
                float v28492 = rcp(abs((v28483 * 2.0f)));
                bool v28493 = v23617 < 0.0f;
                bool v28494 = v23548 < 0.0f;
                float v28498 = select(v28481, v23548, select(v28494, v23617, v28487));
                float v28499 = select(v28480, select(v28493, (-v23548), v23548), v28498);
                uint v28503 = select(v28481, select(v28485, 3u, 2u), select(v28494, 1u, 0u));
                uint v28504 = select(v28480, select(v28493, 5u, 4u), v28503);
                precise float v28505 = v28499 * v28492;
                precise float v28507 = select(v28480, v28486, v28489) * v28492;
                float v28509 = mad((v28505 + 1.5f), 2.0f, -3.0f);
                float v28510 = mad((v28507 + 1.5f), 2.0f, -3.0f);
                float v28511 = -v28509;
                float v28512 = -v28510;
                bool v28513 = v28504 == 1u;
                bool v28515 = v28504 == 2u;
                bool v28516 = v28504 == 3u;
                bool v28518 = v28504 == 4u;
                float v28520 = select(or(v28518, or(v28516, v28515)), v28509, select(v28513, -1.0f, 1.0f));
                bool v28521 = v28504 == 5u;
                float v28522 = select(v28521, v28511, v28520);
                float v28524 = select(v28516, -1.0f, select(v28515, 1.0f, v28512));
                float v28526 = select(v28515, v28510, select(v28513, v28509, v28511));
                float v28528 = select(v28518, 1.0f, select(v28516, v28512, v28526));
                float v28529 = select(v28521, -1.0f, v28528);
                float4 v28530 = cube26.SampleLevel(filter2, float3(v28522, v28524, v28529), 0.0f);
                float4 v28534 = cube27.SampleLevel(filter2, float3(v28522, v28524, v28529), 0.0f);
                float v28546 = v28534.z * v28458;
                float v28547 = v28534.y * v28450;
                float v28548 = mad(v28534.x, v28457, (exposure * v28530.x));
                float v28549 = mad(v28534.y, v28453, (exposure * v28530.y));
                float v28550 = mad(v28534.z, v28456, (exposure * v28530.z));
                float v28551 = v28534.x * v28454;
                v28555 = v28548;
                v28556 = v28551;
                v28557 = v28547;
                v28558 = v28549;
                v28559 = v28546;
                v28560 = v28550;
                v28561 = v28530.x;
                v28562 = v28530.y;
            }
        }
        float v28565 = select(v23599, v28560, mad(v28559, asfloat(v24181), v28560));
        uint v28566 = asuint(v28565);
        uint v28569 = asuint(mad(v28557, asfloat(v24180), v28558));
        float v28570 = mad(v28556, v24179, v28555);
        v28573 = v28570;
        v28574 = v28569;
        v28575 = v28566;
        v28576 = v28566;
        v28577 = v28561;
        v28578 = v28562;
    }
    float3 v28582 = asfloat(params3.Load3((328u + ((v23624.y >> 4u) & 12u))));
    float v28589 = select(v761, 1.0f, 0.0f);
    float v28593 = mad((v28582.x + -1.0f), v28589, 1.0f) * v28573;
    float v28595 = mad((v28582.z + -1.0f), v28589, 1.0f) * asfloat(v28575);
    float v28597 = mad((v28582.y + -1.0f), v28589, 1.0f) * asfloat(v28574);
    bool v28600 = select(v23618, or(and(v645, v644), v23599), true);

    float v29104, v29105, v29106;
    uint v29107;
    float v29108, v29109;
    if (v28600)
    {
        v29104 = v28595;
        v29105 = v28597;
        v29106 = v28593;
        v29107 = v28576;
        v29108 = v28577;
        v29109 = v28578;
    }
    else
    {
        float v28602 = 10000.0f - v179.z;
        float v28603 = 10000.0f - v179.x;
        float v28604 = 10000.0f - v179.y;
        float v28605 = v23619.z + v28602;
        float v28606 = v28605 * v28605;
        bool v28607 = -0.0f < v23617;

        float v28732, v28733, v28734, v28735, v28736;
        if (v28607)
        {
            float v28611 = max(0.0f, v28602);
            precise float v28612 = v28611 * inv23617;
            float v28614 = select((v28611 == 0.0f), 0.0f, v28612);
            uint v28616 = v23624.y & 12u;
            float2 v28618 = asfloat(params1.Load2((1772u + v28616)));
            float2 v28622 = asfloat(params1.Load2((1760u + v28616)));
            float v28626 = mad(v28622.x, mad(v28614, v23548, v28603), v28618.x);
            float2 v28628 = asfloat(probeData.Load2((600u + v23627)));
            float v28631 = mad(v28622.y, mad(v28614, v23549, v28604), v28618.y);
            float4 v28632 = image32.SampleLevel(filter2, float2(v28626, v28631), 0.0f);
            float v28636 = v28604 - v28628.y;
            float v28637 = v28603 - v28628.x;
            float v28644 = mad(v28637, v28637, mad(v28636, v28636, v28606));
            float v28648 = ((sqrt(v28644) - v23619.z) - v23621.x) * v23621.z;
            float v28651 = exposure * v28632.x;
            float v28652 = exposure * v28632.y;
            float v28653 = exposure * v28632.z;

            float v28726, v28727, v28728, v28729, v28730;
            if (0.0f >= saturate(v28648))
            {
                v28726 = v23548;
                v28727 = v23549;
                v28728 = v28651;
                v28729 = v28652;
                v28730 = v28653;
            }
            else
            {
                float v28655 = -v23617;
                float v28656 = abs(v23548);
                float v28657 = abs(v23549);
                float v28658 = abs(v23617);
                bool v28661 = and((v28658 >= v28656), (v28658 >= v28657));
                bool v28662 = v28657 >= v28656;
                float v28664 = select(v28661, v28655, select(v28662, v23549, v23548));
                bool v28666 = v23549 < 0.0f;
                float v28667 = -v23549;
                float v28669 = select(v28662, select(v28666, v23617, v28655), v28667);
                bool v28671 = v28655 < 0.0f;
                bool v28672 = v23548 < 0.0f;
                float v28676 = select(v28662, v23548, select(v28672, v28655, v23617));
                float v28677 = select(v28661, select(v28671, (-v23548), v23548), v28676);
                float v28679 = rcp(abs((v28664 * 2.0f)));
                uint v28683 = select(v28662, select(v28666, 3u, 2u), select(v28672, 1u, 0u));
                uint v28684 = select(v28661, select(v28671, 5u, 4u), v28683);
                precise float v28685 = v28677 * v28679;
                precise float v28687 = select(v28661, v28667, v28669) * v28679;
                float v28689 = mad((v28685 + 1.5f), 2.0f, -3.0f);
                float v28690 = mad((v28687 + 1.5f), 2.0f, -3.0f);
                float v28691 = -v28689;
                float v28692 = -v28690;
                bool v28693 = v28684 == 1u;
                bool v28695 = v28684 == 2u;
                bool v28696 = v28684 == 3u;
                bool v28698 = v28684 == 4u;
                float v28700 = select(or(v28698, or(v28696, v28695)), v28689, select(v28693, -1.0f, 1.0f));
                bool v28701 = v28684 == 5u;
                float v28702 = select(v28701, v28691, v28700);
                float v28704 = select(v28696, -1.0f, select(v28695, 1.0f, v28692));
                float v28706 = select(v28695, v28690, select(v28693, v28689, v28691));
                float v28708 = select(v28698, 1.0f, select(v28696, v28692, v28706));
                float v28709 = select(v28701, -1.0f, v28708);
                float4 v28710 = cube26.SampleLevel(filter2, float3(v28702, v28704, v28709), 0.0f);
                float4 v28714 = cube27.SampleLevel(filter2, float3(v28702, v28704, v28709), 0.0f);
                float v28721 = mad(v28714.x, v28651, (exposure * v28710.x));
                float v28722 = mad(v28714.y, v28652, (exposure * v28710.y));
                float v28723 = mad(v28714.z, v28653, (exposure * v28710.z));
                v28726 = v28721;
                v28727 = v28722;
                v28728 = v28721;
                v28729 = v28722;
                v28730 = v28723;
            }
            v28732 = v28726;
            v28733 = v28727;
            v28734 = v28728;
            v28735 = v28729;
            v28736 = v28730;
        }
        else
        {
            v28732 = v23548;
            v28733 = v23549;
            v28734 = v28606;
            v28735 = v28604;
            v28736 = v28603;
        }

        float v29082, v29083, v29084;
        uint v29085;
        float v29086, v29087;
        if (v28607)
        {
            v29082 = v28734;
            v29083 = v28735;
            v29084 = v28736;
            v29085 = v28576;
            v29086 = v28577;
            v29087 = v28578;
        }
        else
        {
            float2 v28739 = asfloat(probeData.Load2((600u + v23627)));
            float v28742 = v28735 - v28739.y;
            float v28743 = v28736 - v28739.x;
            float v28745 = mad(v28743, v28743, mad(v28742, v28742, v28734));
            float v28749 = ((sqrt(v28745) - v23619.z) - v23621.x) * v23621.z;
            bool v28751 = 0.0f < saturate(v28749);
            float v28752 = select(v28751, 0.0f, 1.0f);

            float v28969, v28970, v28971;
            uint v28972;
            float v28973, v28974;
            if (0.0f >= v28752)
            {
                v28969 = 0.0f;
                v28970 = 0.0f;
                v28971 = 0.0f;
                v28972 = v28576;
                v28973 = v28577;
                v28974 = v28578;
            }
            else
            {
                uint4 v28755 = asuint(constants0[173u]);
                float4 v28757 = constants0[174u];
                float v28759 = float(v28755.w);
                float v28760 = rcp(v28759);
                bool v28763 = 10000.0f > (v28757.x * mad(v28760, 0.5f, 1.0f));

                float v28958, v28959, v28960;
                uint v28961;
                float v28962, v28963;
                if (v28763)
                {
                    v28958 = 0.0f;
                    v28959 = 0.0f;
                    v28960 = 0.0f;
                    v28961 = v28576;
                    v28962 = v28577;
                    v28963 = v28578;
                }
                else
                {
                    uint v28765 = asuint(v28759);
                    uint v28766 = asuint(v28760);

                    uint v28799;
                    if ((((v28765 >> 23u) & 255u) - 1u) <= 250u)
                    {
                        uint v28772 = (v28765 & 0x007fffffu) | 0x00800000u;
                        uint v28775 = v28772 * ((v28766 & 0x007fffffu) | 0x00800000u);
                        float v28780 = asfloat((v28766 & 0x7fffffffu)) * asfloat((v28765 & 0x7f800000u));
                        float v28783 = float(int(v28775)) * (v28780 * 1.1920929e-07f);
                        uint v28786 = v28766 - uint(int(round(v28783)));
                        uint v28789 = v28772 * ((v28786 & 0x007fffffu) | 0x00800000u);
                        uint v28790 = v28789 << 1u;
                        uint v28794 = v28786 - select((int(v28790) > int(v28772)), 1u, 0u);
                        uint v28796 = select((int(v28790) < int((0u - v28772))), 1u, 0u);
                        uint v28797 = v28794 + v28796;
                        v28799 = v28797;
                    }
                    else
                    {
                        v28799 = v28766;
                    }
                    float v28802 = rcp(v28757.x);
                    uint v28805 = uint((4294966784.0f * asfloat(v28799)));
                    float v28807 = mad(v28759, mad(v28736, v28802, 1.0f), -0.5f);
                    float v28808 = mad(v28759, mad(v28735, v28802, 1.0f), -0.5f);
                    uint4 v28809 = asuint(constants0[177u]);
                    uint v28816 = highProduct(v28805, ((0u - v28755.w) * v28805));
                    float v28818 = frac(v28807);
                    float v28820 = select((v28818 >= 1.0f), 0.99999994f, v28818);
                    uint v28821 = WaveReadLaneFirst(uint(int(v28807)));
                    uint v28822 = v28805 + v28816;
                    uint v28823 = WaveReadLaneFirst(uint(int(v28808)));
                    float v28830 = frac(v28808);
                    float v28832 = select((v28830 >= 1.0f), 0.99999994f, v28830);
                    uint v28836 = v28821 - (highProduct(v28821, v28822) * v28755.w);
                    uint v28842 = select((v28755.w <= v28836), (v28836 - v28755.w), v28836);
                    float v28843 = float(v28809.x);
                    float v28846 = rcp(((abs(v28732) - v23617) + abs(v28733)));
                    uint v28847 = select((v28755.w <= v28842), (v28842 - v28755.w), v28842);
                    uint v28848 = v28823 - (highProduct(v28823, v28822) * v28755.w);
                    float v28852 = -0.5f + v28843;
                    uint v28853 = select((v28755.w <= v28848), (v28848 - v28755.w), v28848);
                    float v28857 = mad(((v28732 - v28733) * 0.5f), v28846, 0.5f);
                    uint v28858 = select((v28755.w <= v28853), (v28853 - v28755.w), v28853);
                    uint v28859 = v28821 + 1u;
                    float v28860 = mad(((v28733 + v28732) * 0.5f), v28846, 0.5f);
                    float v28863 = v28857 * v28843;
                    uint v28866 = v28859 - (highProduct(v28859, v28822) * v28755.w);
                    float v28867 = v28860 * v28843;
                    float v28873 = max(min(v28863, 0.5f), min(max(v28863, 0.5f), v28852));
                    uint v28874 = select((v28755.w <= v28866), (v28866 - v28755.w), v28866);
                    float v28878 = max(min(v28867, 0.5f), min(max(v28867, 0.5f), v28852));
                    uint v28882 = select((v28755.w <= v28874), (v28874 - v28755.w), v28874);
                    uint v28883 = v28823 + 1u;
                    float v28887 = rcp(float((v28809.x * v28755.w)));
                    uint v28888 = v28883 - (highProduct(v28883, v28822) * v28755.w);
                    float v28889 = mad(v28843, float(int(v28847)), v28878);
                    uint v28893 = select((v28755.w <= v28888), (v28888 - v28755.w), v28888);
                    float v28894 = mad(v28843, float(int(v28858)), v28873);
                    float v28897 = mad(v28843, float(int(v28882)), v28878);
                    uint v28898 = select((v28755.w <= v28893), (v28893 - v28755.w), v28893);
                    precise float v28899 = v28889 * v28887;
                    float v28901 = select((v28889 == 0.0f), 0.0f, v28899);
                    precise float v28903 = v28894 * v28887;
                    float v28905 = select((v28894 == 0.0f), 0.0f, v28903);
                    float v28906 = mad(v28843, float(int(v28898)), v28873);
                    float4 v28907 = image19.SampleLevel(filter2, float2(v28901, v28905), 0.0f);
                    precise float v28911 = v28897 * v28887;
                    float v28913 = select((v28897 == 0.0f), 0.0f, v28911);
                    float v28914 = 1.0f - v28832;
                    float v28915 = 1.0f - v28820;
                    precise float v28916 = v28906 * v28887;
                    float v28918 = select((v28906 == 0.0f), 0.0f, v28916);
                    float4 v28924 = image19.SampleLevel(filter2, float2(v28913, v28905), 0.0f);
                    float v28928 = v28914 * v28915;
                    float4 v28929 = image19.SampleLevel(filter2, float2(v28901, v28918), 0.0f);
                    float4 v28933 = image19.SampleLevel(filter2, float2(v28913, v28918), 0.0f);
                    uint v28935 = asuint(v28933.x);
                    float v28938 = v28914 * v28820;
                    float v28939 = v28915 * v28832;
                    float v28946 = v28832 * v28820;
                    float v28947 = mad(v28929.y, v28939, mad(v28924.y, v28938, (v28907.y * v28928)));
                    float v28948 = mad(v28929.x, v28939, mad(v28924.x, v28938, (v28907.x * v28928)));
                    float v28949 = mad(v28929.z, v28939, mad(v28924.z, v28938, (v28907.z * v28928)));
                    float v28953 = exposure * mad(v28933.y, v28946, v28947);
                    float v28954 = exposure * mad(v28933.x, v28946, v28948);
                    float v28955 = exposure * mad(v28933.z, v28946, v28949);
                    v28958 = v28953;
                    v28959 = v28954;
                    v28960 = v28955;
                    v28961 = v28935;
                    v28962 = v28933.y;
                    v28963 = v28933.z;
                }
                float v28964 = v28959 * v28752;
                float v28965 = v28958 * v28752;
                float v28966 = v28960 * v28752;
                v28969 = v28966;
                v28970 = v28965;
                v28971 = v28964;
                v28972 = v28961;
                v28973 = v28962;
                v28974 = v28963;
            }
            bool v28979 = and((0.0f == v28969), and((0.0f == v28970), (0.0f == v28971)));
            float v28981 = select(or(v28979, v28751), 0.0f, 1.0f);

            float v29057, v29058, v29059;
            if (!(1.0f > v28981))
            {
                v29057 = v28969;
                v29058 = v28970;
                v29059 = v28971;
            }
            else
            {
                float v28984 = -v23617;
                float v28985 = abs(v28732);
                float v28986 = abs(v28733);
                float v28987 = abs(v23617);
                bool v28990 = and((v28987 >= v28985), (v28987 >= v28986));
                bool v28991 = v28986 >= v28985;
                float v28993 = select(v28990, v28984, select(v28991, v28733, v28732));
                bool v28995 = v28733 < 0.0f;
                float v28996 = -v28733;
                float v28998 = select(v28991, select(v28995, v23617, v28984), v28996);
                bool v29000 = v28984 < 0.0f;
                bool v29001 = v28732 < 0.0f;
                float v29005 = select(v28991, v28732, select(v29001, v28984, v23617));
                float v29006 = select(v28990, select(v29000, (-v28732), v28732), v29005);
                float v29008 = rcp(abs((v28993 * 2.0f)));
                uint v29012 = select(v28991, select(v28995, 3u, 2u), select(v29001, 1u, 0u));
                uint v29013 = select(v28990, select(v29000, 5u, 4u), v29012);
                precise float v29014 = v29006 * v29008;
                precise float v29016 = select(v28990, v28996, v28998) * v29008;
                float v29023 = mad((v29014 + 1.5f), 2.0f, -3.0f);
                float v29024 = mad((v29016 + 1.5f), 2.0f, -3.0f);
                float v29025 = -v29023;
                float v29026 = -v29024;
                bool v29027 = v29013 == 1u;
                bool v29029 = v29013 == 2u;
                bool v29030 = v29013 == 3u;
                bool v29032 = v29013 == 4u;
                float v29034 = select(or(v29032, or(v29030, v29029)), v29023, select(v29027, -1.0f, 1.0f));
                bool v29035 = v29013 == 5u;
                float v29038 = select(v29030, -1.0f, select(v29029, 1.0f, v29026));
                float v29040 = select(v29029, v29024, select(v29027, v29023, v29025));
                float v29042 = select(v29032, 1.0f, select(v29030, v29026, v29040));
                float v29043 = select(v29035, -1.0f, v29042);
                float4 v29044 = cube33.SampleLevel(filter2, float3(select(v29035, v29025, v29034), v29038, v29043), 0.0f);
                float v29048 = 1.0f - v28981;
                float v29052 = mad(exposure, (v29044.x * v29048), v28971);
                float v29053 = mad(exposure, (v29044.y * v29048), v28970);
                float v29054 = mad(exposure, (v29044.z * v29048), v28969);
                v29057 = v29054;
                v29058 = v29053;
                v29059 = v29052;
            }
            float3 v29062 = asfloat(probeData.Load3((1824u + v23627)));
            float v29065 = rcp(v29062.x);
            uint v29066 = asuint(v29065);
            uint v29069 = select(isinf(v29065), (0x7fffffffu & v29066), v29066);
            float v29073 = mad(saturate((17320.508f * asfloat(v29069))), (1.0f - v23629), v23629);
            float v29075 = v29062.z * (v29073 * v29059);
            float v29078 = v29062.z * (v29073 * v29058);
            float v29079 = v29062.z * (v29073 * v29057);
            v29082 = v29075;
            v29083 = v29078;
            v29084 = v29079;
            v29085 = v28972;
            v29086 = v28973;
            v29087 = v28974;
        }
        float v29094 = 1.0f - min(max((-v23617), 0.0001f), 1.0f);
        float v29095 = v29094 * v29094;
        float v29098 = mad(((v29095 * v29095) * v29094), 0.98f, 0.02f);
        float v29099 = mad(v29098, (v29082 - v28593), v28593);
        float v29100 = mad(v29098, (v29083 - v28597), v28597);
        float v29101 = mad(v29098, (v29084 - v28595), v28595);
        v29104 = v29101;
        v29105 = v29100;
        v29106 = v29099;
        v29107 = v29085;
        v29108 = v29086;
        v29109 = v29087;
    }
    float v29110 = asfloat(v23551);
    float v29117 = select(v23599, v29109, ((v29110 * asfloat(v23561)) * v29106));
    float v29119 = select(v23599, v29108, ((v29110 * asfloat(v23560)) * v29105));
    float v29122 = select(v23599, asfloat(v29107), ((v29110 * v23559) * v29104));
    uint v29123 = asuint(v29122);
    result.v29126 = v29123;
    result.v29127 = v29119;
    result.v29128 = v29117;
    return result;
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint groupIndex : SV_GroupIndex)
{
    // Label the two complete waves without assuming a mapping from
    // GroupIndex to lane index or serializing an atomic allocation.
    uint wave = uint(!WaveActiveAnyTrue(groupIndex == 0u));
    uint probeLane = wave * 32u + WaveGetLaneIndex();
    bool probeLeader = (probeLane == 0u);

    // Decode the queue entry, cascade and tile. The reciprocal estimate and
    // both unsigned corrections are part of the packed index calculation.
    uint4 dispatchWords = roots[2u];
    uint queueIndex = group.x + dispatchWords.x;
    uint dataBias = (dispatchWords.y >> 24u) & 12u;
    uint2 gridSize = probeData.Load2((1420u + dataBias));
    uint gridWidth = gridSize.x;
    uint gridHeight = gridSize.y;
    float4 probePair = probeQueue[min(queueIndex, 0x07ffffffu)];
    uint packedProbe = asuint(probePair.x);
    uint atlasIndex = asuint(probePair.y);
    uint localY = probeLane >> 3u;
    uint localX = probeLane & 7u;
    uint randomSeed = mad(probeLane, 0x00c083c5u, 0x3c6ef35fu);
    float4 v179 = constants5[12u];
    float4 v183 = constants3[0u];
    uint4 v185 = asuint(constants3[1u]);
    uint sliceArea = gridHeight * gridWidth;
    float v191 = rcp(float(gridHeight));
    float v193 = rcp(float(gridWidth));
    precise float v194 = 4294966784.0f * v191;
    precise float v195 = 4294966784.0f * rcp(float(sliceArea));
    precise float v196 = 4294966784.0f * v193;
    uint v197 = uint(v194);
    uint v198 = uint(v195);
    uint v199 = uint(v196);
    uint cascade = packedProbe >> 29u;
    uint probeIndex = packedProbe & 0x0fffffffu;
    uint v204 = min(((cascade * v185.y) + probeIndex), 0x07ffffffu);
    float4 probeEntry = probeTable[v204];
    uint probeTag = (asuint(probeEntry.x) >> 17u) & 4095u;
    uint tileX = (atlasIndex & 127u) * 10u;
    uint v215 = v198 + highProduct(v198, ((0u - sliceArea) * v198));
    uint v217 = highProduct(probeIndex, v215);
    uint v221 = probeIndex - (v217 * sliceArea);
    bool v222 = sliceArea <= v221;
    uint v223 = select(v222, (v217 + 1u), v217);
    bool v227 = sliceArea <= select(v222, (v221 - sliceArea), v221);
    uint atlasX = tileX | 1u;
    uint v233 = highProduct(v197, ((0u - gridHeight) * v197));
    float v236 = 0.5f + float(select(v227, (v223 + 1u), v223));
    uint v237 = highProduct(probeIndex, (v197 + v233));
    uint v241 = probeIndex - (v237 * gridHeight);
    precise float v242 = v236 * v193;
    bool v243 = gridHeight <= v241;
    uint v244 = select(v243, (v237 + 1u), v237);
    uint v247 = select(v243, (v241 - gridHeight), v241);
    bool v249 = gridHeight <= v247;
    uint v250 = select(v249, (v244 + 1u), v244);
    uint v255 = v199 + highProduct(v199, ((0u - gridWidth) * v199));
    uint v259 = v250 - (highProduct(v250, v255) * gridWidth);
    uint v262 = select((gridWidth <= v259), (v259 - gridWidth), v259);
    uint v265 = select((gridWidth <= v262), (v262 - gridWidth), v262);
    uint v269 = cascade << 4u;
    float v270 = float(select(v249, (v247 - gridHeight), v247));
    float4 v274 = asfloat(probeData.Load4(((v269 + 1428u) + dataBias)));
    float v281 = asfloat(probeData.Load(((v269 + 1520u) + dataBias)));
    precise float v284 = (0.5f + float(v265)) * v193;
    precise float v285 = (0.5f + v270) * v191;
    float v288 = mad(v274.w, mad(v242, 2.0f, -1.0f), v274.x);
    float v289 = mad(v274.w, mad(v284, 2.0f, -1.0f), v274.y);
    float v290 = mad(v281, mad(v285, 2.0f, -1.0f), v274.z);
    uint v303 = asuint(floor(((-0.25f + v288) - v179.x))) & 0x00ffffffu;
    uint v304 = asuint(floor(((-0.25f + v289) - v179.y))) & 0x00ffffffu;
    uint v308 = 0x3c6ef35fu + (v304 * 0x00c083c5u);
    uint v309 = asuint(floor(((-0.25f + v290) - v179.z))) & 0x00ffffffu;
    uint v312 = mad((v308 & 0x00ffffffu), (randomSeed & 0x00ffffffu), (0x3c6ef35fu + (v303 * 0x00c083c5u)));
    uint tileY = (atlasIndex >> 7u) * 10u;
    uint v315 = 0x3c6ef35fu + (v309 * 0x00c083c5u);
    uint v316 = v312 & 0x00ffffffu;
    uint v318 = mad(v316, (v315 & 0x00ffffffu), v308);
    uint v320 = v318 & 0x00ffffffu;
    uint v321 = mad(v316, v320, v315);
    uint v325 = mad(v320, (v321 & 0x00ffffffu), randomSeed);
    uint v326 = (v318 >> 12u) ^ v318;
    uint v331 = mad(v326, ((v325 >> 12u) ^ v325), ((v312 >> 12u) ^ v312));
    uint v332 = v331 & 0x00ffffffu;
    uint v334 = 0x00ffffffu & mad(v332, ((v321 >> 12u) ^ v321), v326);
    float v339 = mad(v183.z, mad(5.9604645e-08f, float(v332), -0.5f), (0.5f + float(localX)));
    float v340 = mad(v183.z, mad(5.9604645e-08f, float(v334), -0.5f), (0.5f + float(localY)));
    float v341 = mad(0.25f, v339, -1.0f);
    float v343 = mad(0.25f, v340, -1.0f);
    float v349 = (1.0f - abs(v341)) - abs(v343);
    float v352 = 1.0f - abs(v349);
    float v358 = asfloat((0x7fffffffu & asuint(v343))) - asfloat((0x7fffffffu & asuint(v341)));
    float v361 = select((abs(v352) > 0.0f), (0.7853982f * mad(v358, rcp(v352), 1.0f)), 0.0f);
    uint v363 = (atlasIndex << 6u) + probeLane;
    uint atlasY = tileY | 1u;
    uint v368 = (v363 << 2u) + (v363 << 1u);
    uint texelY = atlasY + localY;
    float4 v372 = values25[min(v368, 0x07ffffffu)];
    uint v374 = asuint(v372.x);
    float4 v378 = values25[min((1u | v368), 0x07ffffffu)];
    uint texelX = atlasX + localX;
    float4 v383 = values25[min((2u + v368), 0x07ffffffu)];
    float4 v389 = values25[min((3u + v368), 0x07ffffffu)];
    float4 hit = probeHits.Load(int3(texelX, texelY, 0u));
    float v393 = hit.x;
    float4 v395 = values25[min((4u + v368), 0x07ffffffu)];
    float v396 = v395.x;
    float4 v398 = values25[min((5u + v368), 0x07ffffffu)];
    float v399 = v398.x;
    float v403 = mad(v361, 0.15915494f, (-trunc((0.15915494f * v361))));
    float v404 = -v352;
    float v408 = (v403 - round(v403)) * 6.2831855f;
    uint v414 = 0x7fffffffu & asuint(cos(v408));
    uint v415 = 0x7fffffffu & asuint(sin(v408));
    uint v417 = select((0.0f > v341), (v414 ^ 0x80000000u), v414);
    float v419 = sqrt(mad(v404, v352, 2.0f)) * v352;
    float v420 = mad(v404, v352, 1.0f);
    uint v422 = select((0.0f > v343), (v415 ^ 0x80000000u), v415);
    float v424 = asfloat(v417) * v419;
    float v426 = asfloat(v422) * v419;
    uint v428 = (asuint(v378.x) << 8u) | v374;
    uint v430 = (asuint(v383.x) << 16u) | v428;
    uint v433 = (asuint(v389.x) << 24u) | v430;
    bool hasMaterial = 0u == (1u & v374);
    uint exposureOffset = (dispatchWords.y & 3u) << 2u;
    float exposure = asfloat(params0.Load(8u + exposureOffset));

    uint v525, v526;
    float v527, v528;
    uint v529;
    float v530;
    uint v531, v532, v533, v534, v535, v536;
    float v537;
    if (hasMaterial)
    {
        // Unpack the surface normal and material fields.
        uint v476 = (v374 >> 2u) & 1u;
        float v480 = 0.032258064f * float(((v430 >> 16u) & 31u));
        uint v481 = asuint(v480);
        float v484 = 0.032258064f * float(((v433 >> 21u) & 31u));
        uint v485 = asuint(v484);
        float v486 = 0.032258064f * float(((v433 >> 26u) & 31u));
        float v489 = mad(0.06451613f, float(((v428 >> 11u) & 31u)), -1.0f);
        float v490 = mad(0.06451613f, float(((v428 >> 6u) & 31u)), -1.0f);
        float v496 = (1.0f - abs(v489)) - abs(v490);
        uint v499 = asuint(saturate((-v496)));
        uint v500 = v499 ^ 0x80000000u;
        float v505 = asfloat(select((0.0f <= v489), v500, v499)) + v489;
        float v507 = asfloat(select((0.0f <= v490), v500, v499)) + v490;
        float v510 = mad(v496, v496, mad(v505, v505, (v507 * v507)));
        float v512 = rsqrt(max(v510, 1.1754944e-38f));
        uint v514 = asuint((v507 * v512));
        uint v517 = asuint((v505 * v512));
        uint v519 = asuint((v512 * v496));
        uint v520 = (v374 >> 1u) & 1u;
        uint v521 = select((0 > int(v433)), 0xffffffffu, 0u);
        float v523 = 0.14285715f * float(((v374 >> 3u) & 7u));
        v525 = v521;
        v526 = 0u;
        v527 = 0.0f;
        v528 = 0.0f;
        v529 = v520;
        v530 = v486;
        v531 = v485;
        v532 = v481;
        v533 = v476;
        v534 = v519;
        v535 = v514;
        v536 = v517;
        v537 = v523;
    }
    else
    {
        // Decode the packed fallback radiance.
        float v451 = asfloat(probeData.Load(1828u + dataBias));
        float v454 = exposure * f16tof32((32736u & (v433 >> 17u)));
        float v456 = exposure * f16tof32((32736u & (v430 >> 7u)));
        float v458 = exposure * f16tof32((32736u & (v428 << 3u)));
        float v459 = v451 * v454;
        float v460 = v451 * v456;
        float v461 = v451 * v458;
        uint v462 = asuint(v461);
        bool v470 = or((abs(v461) > 0.0f), or((abs(v460) > 0.0f), (abs(v459) > 0.0f)));
        uint v471 = select(v470, 0xffffffffu, 0u);
        v525 = v471;
        v526 = v462;
        v527 = v460;
        v528 = v459;
        v529 = 0u;
        v530 = 0.0f;
        v531 = 0u;
        v532 = 0u;
        v533 = 0u;
        v534 = 0u;
        v535 = 0u;
        v536 = 0u;
        v537 = 0.0f;
    }

    // Evaluate the update score for this texel.
    uint v539 = asuint(v396);
    uint v540 = asuint(v399);
    uint v543 = v540 << 6u;
    bool needsUpdate = 0xffffffffu == v525;
    uint hitTag = (v543 & 8128u) | (63u & v539);
    uint v547 = (v539 >> 6u) & 1u;
    float hitDistance = max(0.0f, asfloat((0x7fffffffu & asuint(v393))));
    bool nearHit = 10000.0f > hitDistance;

    uint v575, v576, v577;
    float v578;
    if (needsUpdate)
    {
        uint v553 = (v540 >> 7u) & 1u;
        float4 v554 = image39.Load(int3(0u, 0u, 0u));
        float v557 = v554.x * v528;
        float v561 = mad(0.2125f, v557, (0.7154f * (v554.x * v527)));
        bool v564 = 0.25f < mad(0.0721f, (v554.x * asfloat(v526)), v561);
        uint v565 = select((probeTag != hitTag), 1u, 0u) + v553;
        uint v567 = v565 + uint(v564);
        v575 = v553;
        v576 = 0u;
        v577 = v567;
        v578 = v557;
    }
    else
    {
        v575 = v540;
        v576 = 0xffffffffu;
        v577 = v543;
        v578 = 0.0f;
    }

    // One integer partial per wave. Bit 0 marks near hits and bit 1 marks far hits.
    bool inactive = !needsUpdate;
    bool contributes = needsUpdate;
    uint waveScore = WaveActiveSum(select(needsUpdate, v577, 0u));
    if (WaveIsFirstLane())
        sharedWords[199u + wave] = waveScore;
    uint hitClasses = mergeWaves(wave, 0u, WaveActiveBitOr(select(needsUpdate, select(nearHit, 1u, 2u), 0u)));

    uint v29131;
    float v29132, v29133;
    if (hitClasses == 0u)
    {
        v29131 = 0u;
        v29132 = 0.0f;
        v29133 = 0.0f;
    }
    else
    {
        // Resolve the optional heap views and camera-relative coordinates.
        uint4 tableWords = roots[1u];
        bool v600 = WaveActiveAnyTrue(needsUpdate);

        float v619;
        if (v600)
        {
            uint v607 = descriptors.Load((((tableWords.y >> 5u) << 2u) + 12u));
            Buffer<uint4> v612 = ResourceDescriptorHeap[min((v607 & 0x0fffffffu), 0x000f423fu)];
            uint v613 = min(select(inactive, v575, atlasIndex), 0x07ffffffu);
            uint4 v614 = v612[v613];
            float v617 = select(inactive, v578, f16tof32(v614.x));
            v619 = v617;
        }
        else
        {
            v619 = v578;
        }
        uint v620 = asuint(v619);
        bool v624 = and(or((-1000.0f < v619), (-1000.0f > v619)), contributes);

        uint v631;
        if (v624)
        {
            v631 = v620;
        }
        else
        {
            uint4 v626 = asuint(constants3[19u]);
            uint v628 = select(inactive, v620, v626.w);
            v631 = v628;
        }
        float v632 = v290 - v179.z;
        float v633 = select(needsUpdate, 0.0f, asfloat(0xffffffffu));
        float v634 = select(inactive, v633, v632);
        uint v639 = probeData.Load((2028u + dataBias));
        float v641 = asfloat(v631);
        bool v644 = or((-1000.0f < v641), (-1000.0f > v641));
        bool v645 = v634 < v641;
        bool v646 = v639 != 0u;
        bool v649 = select(v646, and(v645, and(v644, contributes)), contributes);

        uint v699, v700, v701;
        if (v649)
        {
            uint v697 = select(inactive, v575, 0x3f800000u);
            v699 = v697;
            v700 = v576;
            v701 = v577;
        }
        else
        {
            float v651 = asfloat(v575);
            float v652 = asfloat(v576);
            float4 v653 = constants0[179u];
            precise float v656 = rcp(v653.x) * 2.0f;
            uint v658 = asuint(select(inactive, v652, v656));
            uint v661 = select(isinf(v656), (0x7fffffffu & v658), v658);
            uint v662 = select(inactive, v577, v661);
            bool v664 = WaveActiveAnyTrue((!inactive));

            float v694;
            if (v664)
            {
                float4 v668 = constants0[33u];
                float4 v671 = constants0[34u];
                float v677 = select(inactive, v652, mad(v668.x, (v288 - v179.x), v671.x));
                float v679 = mad((-(v289 - v179.y)), v668.y, (1.0f - v671.y));
                Texture2D<float4> v684 = ResourceDescriptorHeap[min((v639 & 0x07ffffffu), 0x0009423eu)];
                float4 v685 = v684.SampleLevel(filter0, float2(v677, select(inactive, asfloat(v577), v679)), 0.0f);
                float v691 = saturate((asfloat(v661) * (v653.x + (v632 - v685.x))));
                float v692 = select(inactive, v651, v691);
                v694 = v692;
            }
            else
            {
                v694 = v651;
            }
            uint v695 = asuint(v694);
            v699 = v695;
            v700 = v658;
            v701 = v662;
        }

        // At least one contributor exists here. The sign test is uniform, and
        // all contributing lanes select the same flags, even across waves.
        uint probeFlags = asuint(constants3[5].y);
        bool specialMode = int(probeFlags) < 0;
        bool traceEnabled = !specialMode && asuint(constants3[34].x) == 0u;
        uint lightingFlags = select(or(specialMode, traceEnabled), probeFlags & ~4u, probeFlags);
        uint laneFlags = select(or(specialMode, inactive), v700, lightingFlags);

        bool v761 = probeTag != 0u;
        uint v764 = 0x7fffffffu & asuint(v420);
        uint v766 = select((0.0f > v349), (v764 ^ 0x80000000u), v764);
        bool v767 = 0u != hitTag;
        bool v768 = 8189u != hitTag;
        bool v769 = and(v768, v767);
        uint v770 = select(v769, 0x3f800000u, 0u);
        uint v774 = (tableWords.x >> 5u) << 2u;
        uint recordDescriptor = descriptors.Load((v774 + 372u));
        bool useRecordBias = int(recordDescriptor) < 0;
        uint v780 = select(useRecordBias, 0x0009423fu, (recordDescriptor & 0x0fffffffu));
        ByteAddressBuffer lightRecords = ResourceDescriptorHeap[min(v780, 0x000f423fu)];
        bool v784 = select(nearHit, inactive, true);
        bool noNearHits = (hitClasses & 1u) == 0u;
        uint v6640 = 1772u + dataBias;
        uint lightGridSize = probeData.Load(v6640);

        uint v23547;
        float v23548, v23549, v23550;
        uint v23551;
        float v23552, v23553;
        uint v23554, v23555, v23556;
        float v23557, v23558, v23559;
        uint v23560, v23561, v23562, v23563;
        float v23564;
        uint v23565;
        float v23566, v23567;
        uint v23568, v23569;
        float v23570;
        uint v23571, v23572, v23573, v23574, v23575, v23576;
        uint v23577, v23578, v23579, v23580;
        float v23581;
        uint v23582, v23583, v23584, v23585, v23586, v23587;
        uint v23588, v23589, v23590, v23591, v23592, v23593;
        uint v23594, v23595, v23596, v23597, v23598;
        if (noNearHits)
        {
            v23547 = v766;
            v23548 = v424;
            v23549 = v426;
            v23550 = v290;
            v23551 = v699;
            v23552 = hitDistance;
            v23553 = v634;
            v23554 = v529;
            v23555 = laneFlags;
            v23556 = v701;
            v23557 = v288;
            v23558 = v289;
            v23559 = v530;
            v23560 = v531;
            v23561 = v532;
            v23562 = v631;
            v23563 = v770;
            v23564 = 0.0f;
            v23565 = 0u;
            v23566 = 0.0f;
            v23567 = 0.0f;
            v23568 = v533;
            v23569 = hitTag;
            v23570 = 0.0f;
            v23571 = 0u;
            v23572 = 0u;
            v23573 = v534;
            v23574 = v535;
            v23575 = v536;
            v23576 = 0u;
            v23577 = 0u;
            v23578 = 0u;
            v23579 = 0u;
            v23580 = 0u;
            v23581 = v537;
            v23582 = 0u;
            v23583 = 0u;
            v23584 = 0u;
            v23585 = 0u;
            v23586 = 0u;
            v23587 = 0u;
            v23588 = 0u;
            v23589 = 0u;
            v23590 = 0u;
            v23591 = 0u;
            v23592 = 0u;
            v23593 = 0u;
            v23594 = 0u;
            v23595 = 0u;
            v23596 = 0u;
            v23597 = 0u;
            v23598 = 0u;
        }
        else
        {
            // Reconstruct the hit position and directional lighting inputs.
            bool v795 = and(nearHit, contributes);
            float v796 = asfloat(v535);
            float v797 = v426 * v796;
            float v798 = asfloat(v766);
            float inv798 = rcp(v798);
            float v799 = mad(hitDistance, v798, v290);
            float v800 = select(v795, v799, 0.0f);
            float v801 = mad(hitDistance, v424, v288);
            float v802 = select(v795, v801, 0.0f);
            float v803 = mad(hitDistance, v426, v289);
            float v804 = select(v795, v803, 0.0f);
            float v805 = -v424;
            float v806 = asfloat(v536);
            float v809 = v799 - v179.z;
            float v811 = select(v795, v809, asfloat(v529));
            float v815 = select(v795, (v801 - v179.x), asfloat(laneFlags));
            float v816 = -v798;
            float v817 = asfloat(v534);
            float v819 = v641 - v809;
            float v820 = select(v795, v819, 0.0f);
            float v824 = select(v795, (v803 - v179.y), asfloat(v701));
            float v825 = max(mad(v816, v817, mad(v805, v806, (-v797))), 0.0001f);
            float v827 = select(v795, min(v825, 1.0f), 0.0f);
            float v828 = max(0.0f, v819);
            float v829 = select(v795, v828, 0.0f);
            precise float v830 = 0.0f - v424;
            float v831 = select(v795, v830, 0.0f);
            precise float v832 = 0.0f - v426;
            float v833 = select(v795, v832, 0.0f);
            precise float v834 = 0.0f - v798;
            float v835 = asfloat(v699);
            float v836 = select(v795, v834, v835);
            float v837 = mad(mad(v798, v817, mad(v424, v806, v797)), -2.0f, -0.0f);
            float v839 = select(v795, mad(v806, v837, v424), 0.0f);
            float v841 = select(v795, mad(v796, v837, v426), 0.0f);
            float v843 = select(v795, mad(v817, v837, v798), 0.0f);
            bool v845 = or(v645, select(inactive, false, (1u == v547)));
            float v848 = select(and(v795, and(v644, v845)), v828, 0.0f);

            uint v866, v867;
            if ((probeFlags & 0x00100000u) == 0u)
            {
                uint v864 = asuint(v829);
                v866 = v864;
                v867 = 0u;
            }
            else
            {
                float4 v852 = constants3[6u];
                float4 v854 = constants3[33u];
                bool v856 = and(nearHit, contributes);
                float v857 = v852.y * hitDistance;
                uint v859 = asuint(select(v856, v857, v829));
                uint v862 = asuint(select(v856, max(v854.y, v857), 0.0f));
                v866 = v859;
                v867 = v862;
            }
            bool v869 = select((0.0f < v537), v784, true);

            uint v895;
            float v896, v897;
            uint v898, v899, v900, v901;
            if (v869)
            {
                v895 = v866;
                v896 = v820;
                v897 = 0.0f;
                v898 = 0u;
                v899 = 0u;
                v900 = 0u;
                v901 = 0u;
            }
            else
            {
                float v871 = saturate(v537);
                uint v872 = asuint(v871);
                float v873 = 0.2f * v871;
                float v875 = saturate((v871 + v871));
                uint v876 = asuint(v875);
                bool v877 = 0.0f < v873;
                float v881 = mad((v875 * v875), 0.09137069f, -0.09617967f);
                float v883 = exp2((rcp(max(0.0001f, v873)) * v881));
                precise float v884 = 0.25f * v883;
                float v885 = select(v877, v884, 0.0f);
                float v886 = mad(v883, v883, 3.0f);
                float v887 = select(v877, v886, v873);
                uint v890 = asuint(select(v877, (v884 * v886), 0.0f));
                uint v892 = asuint(mad(-0.6f, v875, 1.0f));
                v895 = v876;
                v896 = v887;
                v897 = v885;
                v898 = v890;
                v899 = 16u;
                v900 = v892;
                v901 = v872;
            }
            uint v902 = asuint(v424);
            uint v903 = asuint(v426);
            uint v904 = asuint(hitDistance);
            bool v905 = v426 == 0.0f;
            uint v906 = asuint(v800);
            uint v907 = asuint(v804);
            uint v908 = asuint(v827);
            uint v909 = asuint(v831);
            uint v910 = asuint(v833);
            uint v911 = asuint(v836);
            uint v912 = asuint(v839);
            uint v913 = asuint(v841);
            uint v914 = asuint(v843);
            bool v915 = and(nearHit, contributes);
            uint v916 = select(v915, 0u, v895);
            float4 v917 = constants3[3u];
            precise float v920 = rcp(v917.y) * 2.0f;
            uint v921 = asuint(v920);
            uint v925 = select(isinf(v920), (0x7fffffffu & v921), v921);
            bool v926 = 0u != v533;
            float v927 = select(v915, 0.0f, v896);
            float v930 = mad((-asfloat(v925)), mad(-0.5f, v917.y, hitDistance), 1.0f);
            float v932 = select(v915, saturate(v930), v537);
            float v933 = select(v915, 0.0f, v897);
            bool v945 = select(nearHit, or(inactive, v769), true);
            bool v947 = select(and(needsUpdate, v926), v945, true);
            uint v1051 = 1840u + dataBias;
            uint cascadeFlags = probeData.Load(v1051);
            uint v1327 = 1748u + dataBias;
            float2 traceParams = asfloat(probeData.Load2(v1327));

            uint v1929, v1930;
            float v1931, v1932;
            uint v1933, v1934, v1935, v1936, v1937, v1938;
            uint v1939, v1940, v1941;
            float v1942;
            uint v1943, v1944, v1945, v1946, v1947, v1948;
            uint v1949, v1950, v1951, v1952, v1953, v1954;
            uint v1955, v1956, v1957, v1958, v1959, v1960;
            uint v1961, v1962, v1963;
            float v1964;
            uint v1965;
            if (v947)
            {
                v1929 = v770;
                v1930 = v916;
                v1931 = v927;
                v1932 = v933;
                v1933 = v533;
                v1934 = v534;
                v1935 = v535;
                v1936 = v536;
                v1937 = v898;
                v1938 = v899;
                v1939 = v900;
                v1940 = v867;
                v1941 = v901;
                v1942 = v932;
                v1943 = v914;
                v1944 = v912;
                v1945 = v909;
                v1946 = v913;
                v1947 = v910;
                v1948 = 0u;
                v1949 = 0u;
                v1950 = 0u;
                v1951 = 0u;
                v1952 = 0u;
                v1953 = 0u;
                v1954 = 0u;
                v1955 = 0u;
                v1956 = 0u;
                v1957 = 0u;
                v1958 = 0u;
                v1959 = v908;
                v1960 = 0u;
                v1961 = 0u;
                v1962 = 0u;
                v1963 = 0u;
                v1964 = 0.0f;
                v1965 = 0u;
            }
            else
            {
                if (!traceEnabled)
                {
                    v1929 = v770;
                    v1930 = 0u;
                    v1931 = 0.0f;
                    v1932 = 0.0f;
                    v1933 = v533;
                    v1934 = v534;
                    v1935 = v535;
                    v1936 = v536;
                    v1937 = v898;
                    v1938 = v899;
                    v1939 = v900;
                    v1940 = v867;
                    v1941 = v901;
                    v1942 = v932;
                    v1943 = v914;
                    v1944 = v912;
                    v1945 = v909;
                    v1946 = v913;
                    v1947 = v910;
                    v1948 = 0u;
                    v1949 = 0u;
                    v1950 = 0u;
                    v1951 = 0u;
                    v1952 = 0u;
                    v1953 = 0u;
                    v1954 = 0u;
                    v1955 = 0u;
                    v1956 = 0u;
                    v1957 = 0u;
                    v1958 = 0u;
                    v1959 = v908;
                    v1960 = 0u;
                    v1961 = 0u;
                    v1962 = 0u;
                    v1963 = 0u;
                    v1964 = 0.0f;
                    v1965 = 0u;
                }
                else
                {
                    TraceProbeRecordsResult traceProbeRecordsResult = traceProbeRecords(
                        dataBias, gridSize, v424, v426, exposure, v530, v531, v532, hitTag, v766, v770, v798, v800,
                        v802, v804, v902, v903, cascadeFlags, traceParams);
                    v1929 = traceProbeRecordsResult.v1929;
                    v1930 = traceProbeRecordsResult.v1930;
                    v1931 = traceProbeRecordsResult.v1931;
                    v1932 = traceProbeRecordsResult.v1932;
                    v1933 = traceProbeRecordsResult.v1933;
                    v1934 = traceProbeRecordsResult.v1934;
                    v1935 = traceProbeRecordsResult.v1935;
                    v1936 = traceProbeRecordsResult.v1936;
                    v1937 = traceProbeRecordsResult.v1937;
                    v1938 = traceProbeRecordsResult.v1938;
                    v1939 = traceProbeRecordsResult.v1939;
                    v1940 = traceProbeRecordsResult.v1940;
                    v1941 = traceProbeRecordsResult.v1941;
                    v1942 = traceProbeRecordsResult.v1942;
                    v1943 = traceProbeRecordsResult.v1943;
                    v1944 = traceProbeRecordsResult.v1944;
                    v1945 = traceProbeRecordsResult.v1945;
                    v1946 = traceProbeRecordsResult.v1946;
                    v1947 = traceProbeRecordsResult.v1947;
                    v1948 = traceProbeRecordsResult.v1948;
                    v1949 = traceProbeRecordsResult.v1949;
                    v1950 = traceProbeRecordsResult.v1950;
                    v1951 = traceProbeRecordsResult.v1951;
                    v1952 = traceProbeRecordsResult.v1952;
                    v1953 = traceProbeRecordsResult.v1953;
                    v1954 = traceProbeRecordsResult.v1954;
                    v1955 = traceProbeRecordsResult.v1955;
                    v1956 = traceProbeRecordsResult.v1956;
                    v1957 = traceProbeRecordsResult.v1957;
                    v1958 = traceProbeRecordsResult.v1958;
                    v1959 = traceProbeRecordsResult.v1959;
                    v1960 = traceProbeRecordsResult.v1960;
                    v1961 = traceProbeRecordsResult.v1961;
                    v1962 = traceProbeRecordsResult.v1962;
                    v1963 = traceProbeRecordsResult.v1963;
                    v1964 = traceProbeRecordsResult.v1964;
                    v1965 = traceProbeRecordsResult.v1965;
                }
            }
            bool v1969 = and(needsUpdate, nearHit);
            bool v1970 = select(v1969, or(and(v926, (!v769)), inactive), true);
            uint v1977 = uint(anyInProbe(wave, 12u, (!v1970)));

            float v17516;
            uint v17517, v17518, v17519, v17520;
            float v17521, v17522;
            uint v17523, v17524;
            float v17525;
            uint v17526, v17527, v17528, v17529, v17530, v17531;
            uint v17532, v17533, v17534, v17535;
            float v17536;
            uint v17537, v17538, v17539, v17540, v17541, v17542;
            uint v17543, v17544, v17545, v17546, v17547, v17548;
            uint v17549, v17550, v17551, v17552, v17553, v17554;
            uint v17555, v17556, v17557;
            if (v1977 == 0u)
            {
                v17516 = v530;
                v17517 = v531;
                v17518 = v532;
                v17519 = v1929;
                v17520 = v1930;
                v17521 = v1931;
                v17522 = v1932;
                v17523 = v1933;
                v17524 = hitTag;
                v17525 = v802;
                v17526 = v906;
                v17527 = v907;
                v17528 = v1934;
                v17529 = v1935;
                v17530 = v1936;
                v17531 = v1937;
                v17532 = v1938;
                v17533 = v1939;
                v17534 = v1940;
                v17535 = v1941;
                v17536 = v1942;
                v17537 = v1943;
                v17538 = v1944;
                v17539 = v1945;
                v17540 = v1946;
                v17541 = v1947;
                v17542 = v1948;
                v17543 = v1949;
                v17544 = v1950;
                v17545 = v1951;
                v17546 = v1952;
                v17547 = v1953;
                v17548 = v1954;
                v17549 = v1955;
                v17550 = v1956;
                v17551 = v1957;
                v17552 = v1958;
                v17553 = v1959;
                v17554 = v1960;
                v17555 = v1961;
                v17556 = v1962;
                v17557 = v1963;
            }
            else
            {
                bool v1980 = select(inactive, false, v769);
                bool v1981 = and(nearHit, v1980);
                bool v1983 = and(needsUpdate, select(v926, v1981, v915));
                float v1984 = asfloat(v1935);
                float v1985 = v1984 - v426;
                float v1986 = asfloat(v1936);
                float v1987 = v1986 - v424;
                float v1988 = asfloat(v1934);
                float v1989 = v1988 - v798;
                float v1993 = mad(v1989, v1989, mad(v1987, v1987, (v1985 * v1985)));
                float v1994 = rsqrt(v1993);
                float v1997 = mad(saturate((hitDistance * 4.0f)), 0.2f, 0.05f);
                float v1998 = min(v1997, hitDistance);
                uint v2003 = mad(0x00c083c5u, (v1945 & 0x00ffffffu), 0x3c6ef35fu);
                uint v2005 = mad(0x00c083c5u, (v1947 & 0x00ffffffu), 0x3c6ef35fu);
                uint v2007 = mad(0x00c083c5u, (v911 & 0x00ffffffu), 0x3c6ef35fu);
                float v2010 = select(v1983, mad((v1998 * v1987), v1994, v802), asfloat(v1930));
                float v2012 = select(v1983, mad((v1998 * v1989), v1994, v800), v1932);
                uint v2014 = v2007 & 0x00ffffffu;
                uint v2015 = mad((v2005 & 0x00ffffffu), v2014, v2003);
                float v2017 = select(v1983, mad((v1998 * v1985), v1994, v804), v1931);
                uint v2019 = v2015 & 0x00ffffffu;
                uint v2020 = mad(v2019, v2014, v2005);
                uint v2021 = (v2015 >> 12u) ^ v2015;
                uint v2024 = mad(v2019, (v2020 & 0x00ffffffu), v2007);
                uint v2025 = (v2020 >> 12u) ^ v2020;
                uint v2027 = (v2024 >> 12u) ^ v2024;
                uint v2029 = v2027 & 0x00ffffffu;
                uint v2030 = mad((v2025 & 0x00ffffffu), v2029, v2021);
                uint v2031 = select(v1983, v2030, v1945);
                uint v2032 = v2030 & 0x00ffffffu;
                uint v2033 = mad(v2032, v2029, v2025);
                uint v2034 = select(v1983, v2033, v1947);
                uint v2035 = v2033 & 0x00ffffffu;
                float v2038 = float((0x00ffffffu & mad(v2032, v2035, v2027)));
                float v2040 = select(v1983, (5.9604645e-08f * v2038), asfloat(v1949));
                float v2044 = select(v1983, (5.9604645e-08f * float(v2035)), asfloat(v1950));
                float v2048 = select(v1983, (5.9604645e-08f * float(v2032)), asfloat(v1951));
                bool v2051 = select(v646, and(v645, and(v644, v915)), v915);
                bool v2054 = select(v646, and(v645, and(v644, v1981)), v1981);

                uint v2107, v2108, v2109;
                if (and(needsUpdate, select(v926, v2054, v2051)))
                {
                    uint v2105 = select(v1983, 0x3f800000u, v1933);
                    v2107 = v2105;
                    v2108 = v2031;
                    v2109 = v2034;
                }
                else
                {
                    bool v2060 = and(nearHit, select(v926, v1980, contributes));
                    bool v2061 = and(needsUpdate, v2060);
                    float v2062 = select(v1983, 1.0f, asfloat(v1933));
                    float v2063 = asfloat(v2031);
                    float4 v2064 = constants0[179u];
                    precise float v2067 = rcp(v2064.x) * 2.0f;
                    uint v2069 = asuint(select(v2061, v2067, v2063));
                    uint v2070 = 0x7fffffffu & v2069;
                    uint v2071 = select(v2061, v2070, v2034);
                    uint v2074 = select(and(v2061, isinf(v2067)), v2070, v2069);
                    bool v2075 = WaveActiveAnyTrue(v2061);

                    float v2102;
                    if (v2075)
                    {
                        float4 v2077 = constants0[33u];
                        float4 v2080 = constants0[34u];
                        float v2085 = select(v2061, mad(v2077.x, v815, v2080.x), v2063);
                        float v2088 = select(v2061, mad((-v824), v2077.y, (1.0f - v2080.y)), v2062);
                        Texture2D<float4> v2092 = ResourceDescriptorHeap[min((v639 & 0x07ffffffu), 0x0009423eu)];
                        float4 v2093 = v2092.SampleLevel(filter0, float2(v2085, v2088), 0.0f);
                        float v2098 = asfloat(v2074) * (v2064.x + (v811 - v2093.x));
                        float v2100 = select(v2061, saturate(v2098), v2062);
                        v2102 = v2100;
                    }
                    else
                    {
                        v2102 = v2062;
                    }
                    uint v2103 = asuint(v2102);
                    v2107 = v2103;
                    v2108 = v2074;
                    v2109 = v2071;
                }

                // Follow the packed layer links, preserving the iteration limits.
                bool v2112 = and(nearHit, select(v926, v1980, contributes));
                bool v2113 = and(needsUpdate, v2112);
                float v2114 = asfloat(v1944);
                float v2115 = abs(v2114);
                float v2117 = abs(asfloat(v1946));
                float v2120 = min(v2115, v2117);
                float v2122 = asfloat(v1943);
                uint v2128 = 0x80000000u & v1944;
                uint v2129 = select(v2113, v2128, v1953);
                float v2130 = sqrt((1.0f - abs(v2122)));
                float4 v2133 = asfloat(probeData.Load4((1588u + dataBias)));
                precise float v2138 = v2120 * rcp((5.421011e-20f + max(v2115, v2117)));
                float v2140 = select((v2120 == 0.0f), 0.0f, v2138);
                float4 v2142 = asfloat(probeData.Load4((1668u + dataBias)));
                float v2148 = mad(mad(v2140, -0.025139097f, 0.041903883f), v2140, 0.08817707f);
                float v2151 = select(v2113, (v2133.w * v2017), v2114);
                float v2152 = mad(mad(v2148, v2140, -0.24733374f), v2140, 0.0061572017f);
                float v2155 = select(v2113, mad(v2133.w, v2010, v2142.x), asfloat(v1956));
                uint v2156 = asuint(v2155);
                float v2159 = select(v2113, mad(v2133.w, v2017, v2142.y), asfloat(v1960));
                uint v2160 = asuint(v2159);
                float v2163 = select(v2113, mad(v2142.w, v2012, v2142.z), asfloat(v1958));
                uint v2164 = asuint(v2163);
                float v2165 = mad(v2152, v2140, 0.63622653f);
                float v2166 = mad(v2165, v2140, 4.0675855e-06f);
                float v2171 = mad((-v2165), v2140, 0.99999595f);
                bool v2173 = and(v2113, (v2115 < v2117));
                uint v2174 = select(v2173, asuint(v2171), asuint(select(v2113, v2166, asfloat(v1952))));
                bool v2175 = 0.0f > v2122;
                float v2177 = select(v2113, (v2133.w * v2010), v2122);
                float v2178 = select(v2173, v2171, v2166);
                float v2179 = -v2178;
                float v2180 = mad(v2130, v2179, v2130);
                float v2181 = select(v2113, v2180, asfloat(v2109));
                float v2186 = select(v2113, (v2178 * v2130), asfloat(select(v1983, v2021, v1948)));
                uint v2187 = select(v2175, asuint(mad(v2179, v2130, 1.0f)), asuint(v2180));
                uint v2188 = select(v2113, v2187, v1954);
                float v2190 = select(v2113, (v2142.w * v2012), asfloat(v2108));
                uint v2192 = 0u;
                uint v2193 = 0u;
                uint v2194 = v2174;
                uint v2195 = v2129;
                uint v2196 = v2188;
                uint v2197 = v1955;
                uint v2198 = v2156;
                uint v2199 = v2164;
                uint v2200 = v2160;
                uint v2201 = v1961;
                bool v2202 = v2113;
                bool v2203 = v2113;

                float v2204, v2207, v2210;
                uint v2226, v2227, v2229, v2231, v2233;
                [loop] while (true)
                {
                    v2204 = asfloat(v2198);
                    v2207 = asfloat(v2200);
                    v2210 = asfloat(v2199);
                    bool v2213 = or((abs(v2207) >= 1.0f), (abs(v2204) >= 1.0f));
                    if (and(or((abs(v2210) >= 1.0f), v2213), v2202))
                    {
                        uint v2224 = select(((cascadeFlags + 0xffffffffu) > v2193), 0xffffffffu, 0u);
                        v2226 = v2224;
                    }
                    else
                    {
                        uint v2217 = select(v2202, 0u, v2201);
                        v2226 = v2217;
                    }
                    v2227 = select(v2202, v2193, v2195);
                    v2229 = select(v2202, (0x7fffffffu & v2198), v2194);
                    v2231 = select(v2202, (0x7fffffffu & v2200), v2196);
                    v2233 = select(v2202, (0x7fffffffu & v2199), v2197);
                    bool v2234 = 0xffffffffu == v2226;
                    uint v2238 = v2192 + 1u;
                    bool v2240 = and(and(v2203, or(v2234, (!v2202))), (v2238 < 4096u));
                    if (!v2240) break;
                    uint v17475 = v2193 + 1u;
                    uint v17476 = v17475 << 4u;
                    float v17484 = asfloat(probeData.Load(1600u + v17476 + dataBias));
                    float4 v17488 = asfloat(probeData.Load4(1668u + v17476 + dataBias));
                    bool v17501 = and(v2234, v2202);
                    float v17503 = select(v17501, mad(v17484, v2010, v17488.x), v2204);
                    uint v17504 = asuint(v17503);
                    float v17506 = select(v17501, mad(v17484, v2017, v17488.y), v2207);
                    uint v17507 = asuint(v17506);
                    float v17509 = select(v17501, mad(v17488.w, v2012, v17488.z), v2210);
                    uint v17510 = asuint(v17509);
                    bool v17512 = or(v2234, (!v2202));
                    v2192 = v2238;
                    v2193 = v17475;
                    v2194 = v2229;
                    v2195 = v2227;
                    v2196 = v2231;
                    v2197 = v2233;
                    v2198 = v17504;
                    v2199 = v17510;
                    v2200 = v17507;
                    v2201 = v2226;
                    v2202 = v17501;
                    v2203 = v17512;
                }
                uint v2242 = asuint(v2186);
                uint v2244 = select(v2113, (v2187 ^ v2128), v1957);
                bool v2245 = select(v926, v1980, contributes);
                bool v2246 = and(nearHit, v2245);
                bool v2247 = and(needsUpdate, v2246);
                uint v2255 = asuint(select(v2247, (1.0f - v2181), v2181));
                float v2265 = float(gridSize.x);
                float v2266 = select(v2247, v2265, 0.0f);
                float inv2266 = rcp(v2266);
                float v2269 = float(gridSize.y);
                float v2270 = select(v2247, v2269, 0.0f);
                float inv2270 = rcp(v2270);
                float v2272 = max(0.0f, mad(v2265, mad(v2207, 0.5f, 0.5f), -0.5f));
                float v2273 = max(0.0f, mad(v2265, mad(v2204, 0.5f, 0.5f), -0.5f));
                uint v2275 = cascadeFlags + 0xffffffffu;
                float v2276 = max(0.0f, mad(v2269, mad(v2210, 0.5f, 0.5f), -0.5f));
                float v2278 = frac(v2272);
                float v2280 = select((v2278 >= 1.0f), 0.99999994f, v2278);
                float v2281 = frac(v2273);
                float v2283 = select((v2281 >= 1.0f), 0.99999994f, v2281);
                float v2285 = select(v2247, floor(v2272), v1964);
                float v2287 = select(v2247, floor(v2273), asfloat(v1965));
                float v2288 = frac(v2276);
                float v2290 = select((v2288 >= 1.0f), 0.99999994f, v2288);
                bool v2291 = v2044 < v2280;
                bool v2292 = v2048 < v2283;
                float v2294 = select(v2247, floor(v2276), asfloat(v1962));
                bool v2295 = v2040 < v2290;
                uint v2297 = select(and(v2247, v2292), 1u, 0u);
                uint v2302 = 1u ^ v2297;
                float v2304 = select(v2295, 1.0f, 0.0f) - v2290;
                float v2305 = (select(v2291, 1.0f, 0.0f) - v2280) * v1984;
                float v2306 = mad((select(v2292, 1.0f, 0.0f) - v2283), v1986, v2305);
                uint v2309 = select((0.0f > mad(v2304, v1988, v2306)), v2302, v2297);
                uint v2313 = select(v2291, 1u, 0u);
                float v2314 = mad(v2304, v1988, mad((float(v2309) - v2283), v1986, v2305));
                uint v2315 = 1u ^ v2313;
                uint v2316 = select(v2247, v2315, 0u);
                bool v2317 = 0.0f > v2314;
                uint v2318 = select(v2317, v2315, v2313);
                uint v2319 = select(v2317, v2297, v2309);
                float v2325 = mad((float(v2319) - v2283), v1986, ((float(v2318) - v2280) * v1984));
                bool v2327 = 0.0f > mad(v2304, v1988, v2325);
                uint v2328 = select(v2327, v2313, v2318);
                uint v2329 = select(v2327, v2297, v2319);
                bool v2331 = select(v2327, (!v2295), v2295);
                float v2339 = mad((float(v2329) - v2283), v1986, ((float(v2328) - v2280) * v1984));
                float v2341 = mad((select(v2331, 1.0f, 0.0f) - v2290), v1988, v2339);
                bool v2342 = 0.0f > v2341;
                uint v2343 = select(v2295, 1u, 0u);
                uint v2344 = select(v2342, v2315, v2328);
                uint v2345 = select(v2342, v2302, v2329);
                uint v2346 = select(v2342, v2343, select(v2331, 1u, 0u));
                uint v2347 = 1u ^ v2343;
                float v2352 = float(v2345) - v2283;
                float v2353 = select(v2247, v2352, 0.0f);
                float v2354 = float(v2346) - v2290;
                float v2355 = select(v2247, v2354, 0.0f);
                float v2357 = mad(v2352, v1986, ((float(v2344) - v2280) * v1984));
                float v2358 = mad(v2354, v1988, v2357);
                float v2359 = select(v2247, v2358, 0.0f);
                bool v2360 = 0.0f > v2358;
                uint v2361 = select(v2360, v2313, v2344);
                uint v2362 = select(v2360, v2302, v2345);
                uint v2363 = select(v2247, v2362, 0u);
                uint v2364 = select(v2360, v2347, v2346);
                float v2372 = mad((float(int(v2362)) - v2283), v1986, ((float(v2361) - v2280) * v1984));
                uint v2373 = uint(float(v2227));
                uint v2374 = select(v2247, v2373, v2199);
                float v2379 = max(max(asfloat(v2229), asfloat(v2231)), asfloat(v2233));
                uint v2381 = asuint(select(v2247, v2379, asfloat(v2227)));
                uint v2384 = select(v2175, v2255, v2242) ^ (0x80000000u & v1946);
                uint v2385 = select(v2247, v2384, v2200);
                bool v2386 = 0.0f > mad((float(v2364) - v2290), v1988, v2372);
                uint v2388 = select(v2247, select((v2275 == v2373), v2381, 0u), v1946);
                uint v2390 = select(v2247, select(v2386, v2347, v2364), v2255);
                uint v2392 = select(v2247, select(v2386, v2315, v2361), v2242);
                uint v2394 = select(v2247, select(v2386, v2297, v2362), v2233);
                float v2395 = asfloat(v2388);
                bool v2398 = and(v926, (!v769));
                bool v2399 = or(v2398, inactive);
                bool v2401 = select(and((1.0f > v2395), v1969), v2399, true);

                uint v3305, v3306, v3307, v3308, v3309, v3310;
                uint v3311, v3312, v3313, v3314, v3315, v3316;
                uint v3317, v3318, v3319, v3320, v3321, v3322;
                uint v3323, v3324, v3325, v3326;
                if (v2401)
                {
                    uint v3290 = asuint(v2285);
                    uint v3291 = asuint(v2287);
                    uint v3292 = asuint(v2294);
                    uint v3293 = select(v2247, v2347, 0u);
                    uint v3294 = asuint(v2353);
                    uint v3295 = asuint(v2355);
                    uint v3296 = asuint(v2359);
                    uint v3297 = select(v2247, v2364, 0u);
                    uint v3298 = select(v2247, 0u, v2229);
                    uint v3299 = select(v2247, 0u, v2226);
                    uint v3300 = select(v2247, 0u, v1963);
                    uint v3301 = select(v2247, 0u, v2198);
                    uint v3302 = select(v2247, 0u, v2381);
                    uint v3303 = select(v2247, 0u, v2231);
                    v3305 = v2390;
                    v3306 = v3298;
                    v3307 = v3302;
                    v3308 = v3303;
                    v3309 = v3301;
                    v3310 = v2244;
                    v3311 = v2374;
                    v3312 = v2385;
                    v3313 = v3299;
                    v3314 = v3292;
                    v3315 = v3300;
                    v3316 = v3290;
                    v3317 = v3291;
                    v3318 = v3293;
                    v3319 = v2297;
                    v3320 = v2363;
                    v3321 = v2316;
                    v3322 = v3297;
                    v3323 = v3296;
                    v3324 = v3294;
                    v3325 = v3295;
                    v3326 = 0u;
                }
                else
                {
                    RefinePrimaryHitResult refinePrimaryHitResult = refinePrimaryHit(
                        dispatchWords, dataBias, gridSize, exposure, hitTag, v769, v926, traceParams, v1929, v1980,
                        v1984, v1986, v1988, v2010, v2012, v2017, v2244, v2285, v2287, v2294, v2297, v2316, v2363,
                        v2374, v2385, v2390, v2392, v2394, v2398, inv2266, inv2270);
                    v3305 = refinePrimaryHitResult.v3305;
                    v3306 = refinePrimaryHitResult.v3306;
                    v3307 = refinePrimaryHitResult.v3307;
                    v3308 = refinePrimaryHitResult.v3308;
                    v3309 = refinePrimaryHitResult.v3309;
                    v3310 = refinePrimaryHitResult.v3310;
                    v3311 = refinePrimaryHitResult.v3311;
                    v3312 = refinePrimaryHitResult.v3312;
                    v3313 = refinePrimaryHitResult.v3313;
                    v3314 = refinePrimaryHitResult.v3314;
                    v3315 = refinePrimaryHitResult.v3315;
                    v3316 = refinePrimaryHitResult.v3316;
                    v3317 = refinePrimaryHitResult.v3317;
                    v3318 = refinePrimaryHitResult.v3318;
                    v3319 = refinePrimaryHitResult.v3319;
                    v3320 = refinePrimaryHitResult.v3320;
                    v3321 = refinePrimaryHitResult.v3321;
                    v3322 = refinePrimaryHitResult.v3322;
                    v3323 = refinePrimaryHitResult.v3323;
                    v3324 = refinePrimaryHitResult.v3324;
                    v3325 = refinePrimaryHitResult.v3325;
                    v3326 = refinePrimaryHitResult.v3326;
                }
                float v3328 = asfloat(v3309);
                float v3331 = select(v2247, (v3328 * v3328), asfloat(v3305));
                float v3332 = asfloat(v3313);
                float v3335 = select(v2247, (v3332 * v3332), asfloat(v2394));
                float v3336 = asfloat(v3315);
                float v3339 = select(v2247, (v3336 * v3336), asfloat(v2392));
                float v3342 = select(v2247, saturate((19.999996f * (-0.95f + v2395))), v2395);
                bool v3346 = and(v645, v644);
                bool v3347 = or(v3346, select(nearHit, or(inactive, v767), true));
                bool v3350 = or((!(0.0f < v3342)), select(needsUpdate, or(v926, v3347), true));

                float v3478, v3479, v3480;
                uint v3481, v3482, v3483, v3484, v3485, v3486;
                uint v3487, v3488, v3489, v3490, v3491, v3492;
                uint v3493, v3494, v3495, v3496, v3497, v3498;
                if (v3350)
                {
                    v3478 = v3331;
                    v3479 = v3339;
                    v3480 = v3335;
                    v3481 = v3309;
                    v3482 = v3310;
                    v3483 = v3311;
                    v3484 = v3312;
                    v3485 = v3313;
                    v3486 = v3314;
                    v3487 = v3315;
                    v3488 = v3316;
                    v3489 = v3317;
                    v3490 = v3318;
                    v3491 = v3319;
                    v3492 = v3320;
                    v3493 = v3321;
                    v3494 = v3322;
                    v3495 = v3323;
                    v3496 = v3324;
                    v3497 = v3325;
                    v3498 = v3326;
                }
                else
                {
                    float v3352 = 1.0233277f * v1986;
                    float v3353 = 1.0233277f * v1984;
                    float v3354 = 1.0233277f * v1988;
                    float3 v3361 = asfloat(probeData.Load3((1996u + dataBias)));
                    float v3365 = mad(v3361.z, v2010, v3361.x);
                    float v3366 = mad(v3361.z, v2017, v3361.y);
                    float4 v3367 = layers13.SampleLevel(filter2, float3(v3365, v3366, 0.0f), 0.0f);
                    float4 v3372 = layers13.SampleLevel(filter2, float3(v3365, v3366, 1.0f), 0.0f);
                    uint v3377 = asuint(v3372.w);
                    float4 v3378 = layers13.SampleLevel(filter2, float3(v3365, v3366, 2.0f), 0.0f);
                    uint v3380 = asuint(v3378.x);
                    uint v3383 = asuint(v3378.z);
                    uint v3385 = asuint(v3378.w);
                    float4 v3386 = layers13.SampleLevel(filter2, float3(v3365, v3366, 3.0f), 0.0f);
                    uint v3388 = asuint(v3386.x);
                    uint v3390 = asuint(v3386.y);
                    uint v3392 = asuint(v3386.z);
                    uint v3394 = asuint(v3386.w);
                    float4 v3395 = layers13.SampleLevel(filter2, float3(v3365, v3366, 4.0f), 0.0f);
                    float4 v3400 = layers13.SampleLevel(filter2, float3(v3365, v3366, 5.0f), 0.0f);
                    float4 v3405 = layers13.SampleLevel(filter2, float3(v3365, v3366, 6.0f), 0.0f);
                    float v3416 = 0.8580852f * v1986;
                    float v3417 = mad(v3372.x, v3353, mad(0.88622755f, v3367.x, (v3367.w * v3352)));
                    float v3418 = mad(v3378.z, v3354, mad(v3372.z, v3353, (0.88622755f * v3367.z)));
                    float v3419 = mad(v3372.w, v3352, mad(v3372.y, v3353, (0.88622755f * v3367.y)));
                    float v3423 = v3416 * v1988;
                    float v3427 = (0.8580852f * v1984) * v1988;
                    uint v3428 = asuint(v3427);
                    float v3429 = 0.4290426f * mad(v1986, v1986, (-(v1984 * v1984)));
                    float v3430 = mad(v3386.x, v3423, mad(v3378.x, v3354, v3417));
                    float v3431 = mad(v3386.y, v3423, mad(v3378.y, v3354, v3419));
                    float v3432 = mad(v3386.z, v3423, mad(v3378.w, v3352, v3418));
                    float v3433 = v3416 * v1984;
                    uint v3434 = asuint(v3433);
                    float v3439 = mad((v1988 * v1988), 0.7431249f, -0.24770829f);
                    uint v3440 = asuint(v3439);
                    float v3441 = mad(v3395.x, v3427, mad(v3386.w, v3429, v3430));
                    float v3442 = mad(v3395.w, v3429, mad(v3395.y, v3427, v3431));
                    float v3443 = mad(v3400.z, v3433, mad(v3395.z, v3427, v3432));
                    float v3447 = mad(v3405.x, v3439, mad(v3400.x, v3433, v3441));
                    uint v3448 = asuint(v3447);
                    float v3449 = mad(v3405.y, v3439, mad(v3400.y, v3433, v3442));
                    uint v3450 = asuint(v3449);
                    float v3451 = mad(v3405.z, v3439, mad(v3400.w, v3429, v3443));
                    uint v3452 = asuint(v3451);
                    float v3459 = asfloat(v2107) * (1.0f - asfloat(v1929));
                    float v3462 = max(0.0f, (exposure * v3451));
                    uint v3463 = asuint(v3462);
                    float v3465 = mad(v3459, max(0.0f, (exposure * v3447)), (-v3331));
                    uint v3466 = asuint(v3465);
                    float v3468 = mad(v3459, max(0.0f, (exposure * v3449)), (-v3335));
                    uint v3469 = asuint(v3468);
                    float v3471 = mad(v3459, v3462, (-v3339));
                    uint v3472 = asuint(v3471);
                    float v3473 = mad(v3465, v3342, v3331);
                    float v3474 = mad(v3468, v3342, v3335);
                    float v3475 = mad(v3471, v3342, v3339);
                    v3478 = v3473;
                    v3479 = v3475;
                    v3480 = v3474;
                    v3481 = v3472;
                    v3482 = v3466;
                    v3483 = v3469;
                    v3484 = v3463;
                    v3485 = v3450;
                    v3486 = v3452;
                    v3487 = v3448;
                    v3488 = v3434;
                    v3489 = v3440;
                    v3490 = v3428;
                    v3491 = v3377;
                    v3492 = v3380;
                    v3493 = v3383;
                    v3494 = v3385;
                    v3495 = v3388;
                    v3496 = v3390;
                    v3497 = v3392;
                    v3498 = v3394;
                }
                uint v3499 = asuint(v3342);
                float v3501 = select(v2247, (0.31830987f * v3480), v3480);
                uint v3504 = asuint(select(v2247, (v2133.x + v2177), v2177));
                uint v3507 = asuint(select(v2247, (v2133.y + v2151), v2151));
                uint v3510 = asuint(select(v2247, (v2133.z + v2190), v2190));
                uint v3512 = 0u;
                uint v3513 = 0u;
                uint v3514 = v3504;
                uint v3515 = v3507;
                uint v3516 = v3510;
                uint v3517 = v3499;
                uint v3518 = v3483;
                uint v3519 = v3484;
                uint v3520 = v3485;
                bool v3521 = v2247;
                bool v3522 = v2247;

                float v3523, v3526, v3529;
                uint v3532, v3534, v3536, v3538;
                [loop] while (true)
                {
                    v3523 = asfloat(v3514);
                    bool v3525 = abs(v3523) < 1.0f;
                    v3526 = asfloat(v3515);
                    bool v3528 = abs(v3526) < 1.0f;
                    v3529 = asfloat(v3516);
                    bool v3531 = abs(v3529) < 1.0f;
                    v3532 = select(v3521, v3513, v3519);
                    v3534 = select(v3521, (0x7fffffffu & v3514), v3517);
                    v3536 = select(v3521, (0x7fffffffu & v3515), v3518);
                    v3538 = select(v3521, (0x7fffffffu & v3516), v3520);
                    bool v3539 = v2275 <= v3513;
                    bool v3543 = select(v3539, v3521, and(v3531, and(v3528, and(v3525, v3521))));
                    uint v3546 = v3512 + 1u;
                    if (!and(and(v3522, (!v3543)), (v3546 < 4096u))) break;
                    uint v17435 = v3513 + 1u;
                    uint v17436 = v17435 << 4u;
                    float4 v17444 = asfloat(probeData.Load4(1588u + v17436 + dataBias));
                    float v17459 = asfloat(probeData.Load(1680u + v17436 + dataBias));
                    bool v17464 = select(or(v3539, and(v3531, and(v3528, v3525))), false, v3521);
                    float v17466 = select(v17464, mad(v17444.w, v2010, v17444.x), v3523);
                    uint v17467 = asuint(v17466);
                    float v17469 = select(v17464, mad(v17444.w, v2017, v17444.y), v3526);
                    uint v17470 = asuint(v17469);
                    float v17472 = select(v17464, mad(v17459, v2012, v17444.z), v3529);
                    uint v17473 = asuint(v17472);
                    v3512 = v3546;
                    v3513 = v17435;
                    v3514 = v17467;
                    v3515 = v17470;
                    v3516 = v17473;
                    v3517 = v3534;
                    v3518 = v3536;
                    v3519 = v3532;
                    v3520 = v3538;
                    v3521 = v17464;
                    v3522 = true;
                }
                float v3553 = select(v2247, (0.31830987f * v3478), asfloat(v3482));
                float v3560 = select(v2247, (0.31830987f * v3479), asfloat(v3481));
                uint v3561 = uint(float(v3532));
                uint v3562 = select(v2247, v3561, v3487);
                float v3564 = asfloat(v3536);
                float v3567 = max(max(asfloat(v3534), v3564), asfloat(v3538));
                float v3569 = max(0.0f, mad(v2266, mad(v3526, 0.5f, 0.5f), -0.5f));
                float v3572 = max(0.0f, mad(v2266, mad(v3523, 0.5f, 0.5f), -0.5f));
                float v3574 = select(v2247, floor(v3569), v3479);
                float v3575 = frac(v3569);
                float v3577 = select((v3575 >= 1.0f), 0.99999994f, v3575);
                float v3578 = max(0.0f, mad(v2270, mad(v3529, 0.5f, 0.5f), -0.5f));
                float v3580 = select(v2247, select((v2275 == v3561), v3567, 0.0f), v3523);
                float v3582 = select(v2247, floor(v3572), v3478);
                float v3583 = frac(v3572);
                float v3585 = select((v3583 >= 1.0f), 0.99999994f, v3583);
                bool v3586 = v2044 < v3577;
                float v3588 = select(v2247, floor(v3578), v3564);
                float v3589 = frac(v3578);
                float v3591 = select((v3589 >= 1.0f), 0.99999994f, v3589);
                bool v3592 = v2048 < v3585;
                uint v3593 = select(v3586, 1u, 0u);
                bool v3594 = v2040 < v3591;
                uint v3597 = select(v3592, 1u, 0u);
                uint v3598 = select(v3594, 1u, 0u);
                float v3601 = (select(v3586, 1.0f, 0.0f) - v3577) * v1984;
                float v3603 = select(v3594, 1.0f, 0.0f) - v3591;
                float v3604 = mad((select(v3592, 1.0f, 0.0f) - v3585), v1986, v3601);
                uint v3607 = 1u ^ v3597;
                uint v3608 = select((0.0f > mad(v3603, v1988, v3604)), v3607, v3597);
                float v3613 = mad(v3603, v1988, mad((float(v3608) - v3585), v1986, v3601));
                bool v3614 = 0.0f > v3613;
                uint v3615 = 1u ^ v3593;
                uint v3616 = select(v3614, v3597, v3608);
                uint v3617 = select(v3614, v3615, v3593);
                float v3624 = mad((float(v3616) - v3585), v1986, ((float(v3617) - v3577) * v1984));
                bool v3626 = 0.0f > mad(v3603, v1988, v3624);
                uint v3627 = select(v3626, v3597, v3616);
                uint v3628 = select(v3626, v3593, v3617);
                bool v3630 = select(v3626, (!v3594), v3594);
                uint v3632 = select(v2247, select(v3630, 0x3f800000u, 0u), v3494);
                float v3636 = asfloat(v3632);
                float v3641 = mad((float(v3627) - v3585), v1986, ((float(v3628) - v3577) * v1984));
                bool v3643 = 0.0f > mad((v3636 - v3591), v1988, v3641);
                uint v3644 = select(v3643, v3615, v3628);
                uint v3645 = select(v3643, v3607, v3627);
                uint v3646 = select(v3643, v3598, select(v3630, 1u, 0u));
                uint v3647 = 1u ^ v3598;
                float v3653 = float(v3646) - v3591;
                uint v3655 = asuint(select(v2247, v3653, v3636));
                float v3657 = mad((float(v3645) - v3585), v1986, ((float(v3644) - v3577) * v1984));
                float v3658 = mad(v3653, v1988, v3657);
                float v3659 = select(v2247, v3658, asfloat(v3493));
                bool v3660 = 0.0f > v3658;
                uint v3661 = select(v3660, v3593, v3644);
                uint v3662 = select(v3660, v3607, v3645);
                uint v3663 = select(v3660, v3647, v3646);
                float v3664 = float(v3661);
                float v3665 = select(v2247, v3664, asfloat(v3492));
                float v3666 = float(int(v3662));
                float v3668 = select(v2247, v3666, asfloat(v3491));
                float v3674 = mad((v3666 - v3585), v1986, ((v3664 - v3577) * v1984));
                bool v3676 = 0.0f > mad((float(v3663) - v3591), v1988, v3674);
                uint v3678 = select(v2247, select(v3676, v3647, v3663), v3534);
                uint v3680 = select(v2247, select(v3676, v3597, v3662), v3515);
                uint v3682 = select(v2247, select(v3676, v3615, v3661), v3516);
                bool v3685 = select(and((1.0f > v3580), v1969), v2399, true);

                uint v4297, v4298, v4299, v4300, v4301, v4302;
                uint v4303, v4304, v4305, v4306, v4307, v4308;
                uint v4309, v4310, v4311, v4312, v4313, v4314;
                if (v3685)
                {
                    uint v4284 = asuint(v3574);
                    uint v4285 = asuint(v3582);
                    uint v4286 = asuint(v3588);
                    uint v4287 = select(v2247, v3615, v3489);
                    uint v4288 = asuint(v3659);
                    uint v4289 = select(v2247, v3663, v3490);
                    uint v4290 = asuint(v3665);
                    uint v4291 = asuint(v3668);
                    uint v4292 = select(v2247, 0u, v3486);
                    uint v4293 = select(v2247, 0u, v3532);
                    uint v4294 = select(v2247, 0u, v3538);
                    uint v4295 = select(v2247, 0u, v3488);
                    v4297 = v4285;
                    v4298 = v4284;
                    v4299 = v4286;
                    v4300 = v4293;
                    v4301 = v4294;
                    v4302 = v4292;
                    v4303 = v3562;
                    v4304 = v4295;
                    v4305 = v4287;
                    v4306 = v4289;
                    v4307 = v4291;
                    v4308 = v4290;
                    v4309 = v4288;
                    v4310 = v3655;
                    v4311 = v3495;
                    v4312 = v3496;
                    v4313 = v3497;
                    v4314 = v3498;
                }
                else
                {
                    RefineSecondaryHitResult refineSecondaryHitResult = refineSecondaryHit(
                        dataBias, gridSize, hitTag, v769, v926, traceParams, v1929, v1980, v1984, v1986, v1988,
                        v2010, v2012, v2017, v2398, inv2266, inv2270, v3495, v3496, v3497, v3498, v3562, v3574,
                        v3582, v3588, v3655, v3678, v3680, v3682);
                    v4297 = refineSecondaryHitResult.v4297;
                    v4298 = refineSecondaryHitResult.v4298;
                    v4299 = refineSecondaryHitResult.v4299;
                    v4300 = refineSecondaryHitResult.v4300;
                    v4301 = refineSecondaryHitResult.v4301;
                    v4302 = refineSecondaryHitResult.v4302;
                    v4303 = refineSecondaryHitResult.v4303;
                    v4304 = refineSecondaryHitResult.v4304;
                    v4305 = refineSecondaryHitResult.v4305;
                    v4306 = refineSecondaryHitResult.v4306;
                    v4307 = refineSecondaryHitResult.v4307;
                    v4308 = refineSecondaryHitResult.v4308;
                    v4309 = refineSecondaryHitResult.v4309;
                    v4310 = refineSecondaryHitResult.v4310;
                    v4311 = refineSecondaryHitResult.v4311;
                    v4312 = refineSecondaryHitResult.v4312;
                    v4313 = refineSecondaryHitResult.v4313;
                    v4314 = refineSecondaryHitResult.v4314;
                }
                uint v4315 = asuint(v2040);
                uint v4316 = asuint(v2044);
                uint v4317 = asuint(v2048);
                uint v4320 = select((0.0f == asfloat(v4302)), v4301, v4304);
                bool v4324 = and((0.0f == asfloat(v4300)), v2247);
                uint v4325 = select(v4324, 0u, select(v2247, v4320, v4299));
                float v4332 = asfloat(v2107);
                float v4334 = (v4332 * select(v768, 1.0f, 0.0f)) * saturate((19.999996f * (-0.95f + v3580)));
                float v4336 = select(and((1.0f < v3580), v4324), v4334, asfloat(v4325));
                uint v4337 = select(v2247, 0u, v4302);
                uint v4338 = select(v2247, 0x3f800000u, v3682);
                float v4339 = select(v2247, 0.0f, v2010);
                uint v4340 = select(v2247, 0x3f800000u, v4297);
                uint v4341 = select(v2247, 0x3f800000u, v4298);
                float v4342 = select(v2247, 0.0f, v2017);
                float v4343 = select(v2247, 0.0f, v2012);
                float v4344 = select(v2247, 0.0f, v3580);
                uint v4345 = select(v2247, 0u, v3680);
                uint v4346 = select(v2247, 0u, v3678);
                float v6430 = v804 * v804;
                float v6448 = mad(v802, v802, v6430);
                float v6449 = mad(v800, v800, v6448);
                float hitRadius = sqrt(v6449);

                float v6541, v6542, v6543, v6544;
                uint v6545, v6546, v6547, v6548, v6549, v6550;
                uint v6551, v6552, v6553, v6554, v6555, v6556;
                uint v6557, v6558, v6559, v6560, v6561, v6562;
                uint v6563, v6564, v6565, v6566, v6567, v6568;
                uint v6569, v6570, v6571;
                if ((lightingFlags & 4u) == 0u)
                {
                    v6541 = v4339;
                    v6542 = v4342;
                    v6543 = v4343;
                    v6544 = v4344;
                    v6545 = v4345;
                    v6546 = v4338;
                    v6547 = v4346;
                    v6548 = v4340;
                    v6549 = v4341;
                    v6550 = v4315;
                    v6551 = v4316;
                    v6552 = v4317;
                    v6553 = v3306;
                    v6554 = v3307;
                    v6555 = v3308;
                    v6556 = v1959;
                    v6557 = v4300;
                    v6558 = v4301;
                    v6559 = v4337;
                    v6560 = v4303;
                    v6561 = v4304;
                    v6562 = v4305;
                    v6563 = v4306;
                    v6564 = v4307;
                    v6565 = v4308;
                    v6566 = v4309;
                    v6567 = v4310;
                    v6568 = v4311;
                    v6569 = v4312;
                    v6570 = v4313;
                    v6571 = v4314;
                }
                else
                {
                    float4 v4352 = image41.SampleLevel(filter1, float2(asfloat(v1959), select(v2247, 0.5f, v4339)), 0.0f);
                    uint v4358 = select(v2247, asuint(v4352.y), v4345);
                    uint v4359 = select(v2247, asuint(v4352.z), v4338);
                    float v4362 = select(v2247, (v4352.z * v3553), v4344);
                    float v4364 = select(v2247, (v4352.z * v3501), v4343);
                    float v4366 = select(v2247, (v4352.z * v3560), v4342);
                    float v4368 = select(v2247, (0.04f * (v4352.y - v4352.x)), v4339);
                    bool v4371 = select(and((0u != v1938), v1969), v2399, true);

                    float v6365, v6366, v6367;
                    uint v6368, v6369, v6370, v6371, v6372, v6373;
                    uint v6374, v6375, v6376, v6377, v6378, v6379;
                    uint v6380, v6381, v6382, v6383, v6384, v6385;
                    uint v6386, v6387, v6388, v6389, v6390, v6391;
                    if (v4371)
                    {
                        uint v6363 = select(v2247, 0u, v4337);
                        v6365 = v4366;
                        v6366 = v4364;
                        v6367 = v4362;
                        v6368 = v4358;
                        v6369 = v4359;
                        v6370 = v4346;
                        v6371 = v4340;
                        v6372 = v4341;
                        v6373 = v4315;
                        v6374 = v4316;
                        v6375 = v4317;
                        v6376 = v1959;
                        v6377 = v4300;
                        v6378 = v4301;
                        v6379 = v6363;
                        v6380 = v4303;
                        v6381 = v4304;
                        v6382 = v4305;
                        v6383 = v4306;
                        v6384 = v4307;
                        v6385 = v4308;
                        v6386 = v4309;
                        v6387 = v4310;
                        v6388 = v4311;
                        v6389 = v4312;
                        v6390 = v4313;
                        v6391 = v4314;
                    }
                    else
                    {
                        bool v4377 = asfloat(probeData.Load((2012u + dataBias))) < asfloat(v1941);
                        bool v4378 = select(v4377, v2398, true);
                        if (v4378)
                        {
                            v6365 = v4366;
                            v6366 = v4364;
                            v6367 = v4362;
                            v6368 = v4358;
                            v6369 = v4359;
                            v6370 = v4346;
                            v6371 = v4340;
                            v6372 = v4341;
                            v6373 = v4315;
                            v6374 = v4316;
                            v6375 = v4317;
                            v6376 = v1959;
                            v6377 = v4300;
                            v6378 = v4301;
                            v6379 = 0u;
                            v6380 = v4303;
                            v6381 = v4304;
                            v6382 = v4305;
                            v6383 = v4306;
                            v6384 = v4307;
                            v6385 = v4308;
                            v6386 = v4309;
                            v6387 = v4310;
                            v6388 = v4311;
                            v6389 = v4312;
                            v6390 = v4313;
                            v6391 = v4314;
                        }
                        else
                        {
                            TraceAdditionalLayersResult traceAdditionalLayersResult = traceAdditionalLayers(
                                dispatchWords, dataBias, gridSize, v424, v426, exposure, v529, hitTag, v769, v798, v800,
                                v802, v804, v926, traceParams, v1929, v1937, v1980, v1981, v1984, v1986, v1988, v2040,
                                v2044, v2048, v2133, v2142, v2266, v2270, v2275, v2398, inv2266, inv2270, v3346, v4332,
                                v4362, v4364, v4366);
                            v6365 = traceAdditionalLayersResult.v6365;
                            v6366 = traceAdditionalLayersResult.v6366;
                            v6367 = traceAdditionalLayersResult.v6367;
                            v6368 = traceAdditionalLayersResult.v6368;
                            v6369 = traceAdditionalLayersResult.v6369;
                            v6370 = traceAdditionalLayersResult.v6370;
                            v6371 = traceAdditionalLayersResult.v6371;
                            v6372 = traceAdditionalLayersResult.v6372;
                            v6373 = traceAdditionalLayersResult.v6373;
                            v6374 = traceAdditionalLayersResult.v6374;
                            v6375 = traceAdditionalLayersResult.v6375;
                            v6376 = traceAdditionalLayersResult.v6376;
                            v6377 = traceAdditionalLayersResult.v6377;
                            v6378 = traceAdditionalLayersResult.v6378;
                            v6379 = traceAdditionalLayersResult.v6379;
                            v6380 = traceAdditionalLayersResult.v6380;
                            v6381 = traceAdditionalLayersResult.v6381;
                            v6382 = traceAdditionalLayersResult.v6382;
                            v6383 = traceAdditionalLayersResult.v6383;
                            v6384 = traceAdditionalLayersResult.v6384;
                            v6385 = traceAdditionalLayersResult.v6385;
                            v6386 = traceAdditionalLayersResult.v6386;
                            v6387 = traceAdditionalLayersResult.v6387;
                            v6388 = traceAdditionalLayersResult.v6388;
                            v6389 = traceAdditionalLayersResult.v6389;
                            v6390 = traceAdditionalLayersResult.v6390;
                            v6391 = traceAdditionalLayersResult.v6391;
                        }
                    }
                    float v6395 = asfloat(v3306);
                    uint v6398 = asuint(select(v2247, (v6395 - v3560), v6395));
                    uint v6399 = dispatchWords.y & 12u;
                    float2 v6401 = asfloat(params1.Load2((1772u + v6399)));
                    float v6406 = asfloat(params1.Load((1744u + v6399)));
                    float3 v6409 = asfloat(params1.Load3((1756u + v6399)));
                    float v6415 = asfloat(v6369);
                    float v6416 = select(v2247, mad(v6409.y, v815, v6401.x), v6415);
                    float v6419 = asfloat(select(v2247, asuint(v6401.y), v6368));
                    float v6421 = select(v2247, mad(v6409.z, v824, v6419), v6419);
                    float4 v6424 = image34.SampleLevel(filter2, float2(v6416, v6421), 0.0f);
                    float4 v6428 = image43.SampleLevel(filter2, float2(v6416, v6421), 0.0f);
                    float3 v6432 = asfloat(probeData.Load3((1944u + dataBias)));
                    float4 v6437 = asfloat(probeData.Load4((1960u + dataBias)));
                    float4 v6443 = asfloat(probeData.Load4((1976u + dataBias)));
                    float v6451 = rcp(v6432.z);
                    uint v6454 = asuint(select(v2247, v6451, asfloat(v6373)));
                    float v6458 = (1.0f - asfloat(v1929)) - saturate(mad(v6432.x, hitRadius, v6432.y));
                    float v6462 = max(0.0f, v6458);
                    uint v6464 = select(and(v2247, isinf(v6451)), (0x7fffffffu & v6454), v6454);
                    float v6466 = asfloat(select(v2247, asuint(v6424.x), v6370));
                    float v6467 = mad((-(v6409.x - v6406)), v6466, (v811 - v6406));
                    float v6471 = mad((v6443.x - v6437.y), v6462, v6437.y);
                    float v6472 = mad((v6443.y - v6437.z), v6462, v6437.z);
                    float v6473 = mad((v6437.w - v6437.x), v6462, v6437.x);
                    float v6477 = asfloat(v3308);
                    float v6479 = select(v2247, (v6477 - v3501), asfloat(v3307));
                    uint v6480 = asuint(v6479);
                    float v6481 = 1.0f - v6473;
                    uint v6483 = asuint(select(v2247, v6481, v6477));
                    float v6484 = asfloat(v6464);
                    float v6485 = v6484 * mad((-v6432.z), v6428.x, (v6467 - v6443.w));
                    float v6486 = saturate(v6485);
                    float v6488 = 1.0f - v6471;
                    uint v6491 = asuint(select(v2247, v6488, asfloat(v6376)));
                    float v6496 = 1.0f - v4368;
                    float v6498 = saturate((v6428.x * v6443.z));
                    float v6499 = mad(v6488, v6486, (-1.0f + v6471));
                    uint v6501 = asuint(select(v2247, v6499, asfloat(v6377)));
                    float v6502 = mad((1.0f - v6472), v6486, (-1.0f + v6472));
                    uint v6504 = asuint(select(v2247, v6502, asfloat(v6375)));
                    float v6509 = v3553 * v4368;
                    uint v6511 = asuint(select(v2247, v6509, v6484));
                    float v6512 = mad(mad(v6481, v6486, (-1.0f + v6473)), v6498, 1.0f);
                    uint v6514 = asuint(select(v2247, v6512, asfloat(v6372)));
                    float v6515 = v3501 * v4368;
                    uint v6517 = asuint(select(v2247, v6515, asfloat(v6374)));
                    float v6518 = mad(v6502, v6498, 1.0f);
                    uint v6520 = asuint(select(v2247, v6518, v6415));
                    float v6522 = mad(v6499, v6498, 1.0f);
                    uint v6524 = asuint(select(v2247, v6522, asfloat(v6371)));
                    float v6526 = select(v2247, ((v6367 * v6496) * v6512), v6466);
                    uint v6527 = asuint(v6526);
                    float v6529 = select(v2247, ((v6365 * v6496) * v6518), v6367);
                    float v6531 = select(v2247, ((v3560 * v4368) * v6518), v4368);
                    float v6533 = select(v2247, ((v6366 * v6496) * v6522), v6419);
                    uint v6534 = asuint(v6533);
                    float v6536 = select(v2247, (v6515 * v6522), v6365);
                    float v6538 = select(v2247, (v6509 * v6512), v6366);
                    v6541 = v6531;
                    v6542 = v6536;
                    v6543 = v6538;
                    v6544 = v6529;
                    v6545 = v6534;
                    v6546 = v6520;
                    v6547 = v6527;
                    v6548 = v6524;
                    v6549 = v6514;
                    v6550 = v6511;
                    v6551 = v6517;
                    v6552 = v6504;
                    v6553 = v6398;
                    v6554 = v6480;
                    v6555 = v6483;
                    v6556 = v6491;
                    v6557 = v6501;
                    v6558 = v6378;
                    v6559 = v6379;
                    v6560 = v6380;
                    v6561 = v6381;
                    v6562 = v6382;
                    v6563 = v6383;
                    v6564 = v6384;
                    v6565 = v6385;
                    v6566 = v6386;
                    v6567 = v6387;
                    v6568 = v6388;
                    v6569 = v6389;
                    v6570 = v6390;
                    v6571 = v6391;
                }
                uint v6572 = asuint(v3501);
                uint v6573 = asuint(v3553);
                uint v6574 = asuint(v3560);
                uint v6575 = asuint(v4336);

                uint v11130, v11131, v11132, v11133, v11134, v11135;
                uint v11136;
                float v11137, v11138;
                uint v11139, v11140, v11141, v11142, v11143, v11144;
                uint v11145, v11146, v11147, v11148, v11149, v11150;
                uint v11151, v11152, v11153, v11154, v11155, v11156;
                uint v11157, v11158, v11159, v11160, v11161, v11162;
                uint v11163, v11164, v11165;
                if ((lightingFlags & 1u) == 0u)
                {
                    v11130 = v1935;
                    v11131 = v1936;
                    v11132 = v1937;
                    v11133 = v1938;
                    v11134 = v1939;
                    v11135 = v1940;
                    v11136 = v1941;
                    v11137 = v1942;
                    v11138 = v6544;
                    v11139 = v6545;
                    v11140 = v6547;
                    v11141 = v6550;
                    v11142 = v6551;
                    v11143 = v6552;
                    v11144 = v6553;
                    v11145 = v6554;
                    v11146 = v6555;
                    v11147 = v6572;
                    v11148 = v6574;
                    v11149 = v6573;
                    v11150 = v6575;
                    v11151 = v6556;
                    v11152 = v6557;
                    v11153 = v6558;
                    v11154 = v6559;
                    v11155 = v6560;
                    v11156 = v6561;
                    v11157 = v6562;
                    v11158 = v6563;
                    v11159 = v6564;
                    v11160 = v6565;
                    v11161 = v6566;
                    v11162 = v6567;
                    v11163 = v6568;
                    v11164 = v6569;
                    v11165 = v6570;
                }
                else
                {
                    ShadeDirectHitsResult shadeDirectHitsResult = shadeDirectHits(
                        wave, dispatchWords, dataBias, v179, v183, needsUpdate, hitTag, hitDistance, inactive,
                        lightingFlags, v767, v768, v769, v774, v800, v802, v804, v811, v815, v824, v848, v926, v945,
                        v1929, v1934, v1935, v1936, v1937, v1938, v1939, v1940, v1941, v1942, v1969, v1980, v1984,
                        v1986, v1988, v2245, v2247, v2398, v2399, v4332, hitRadius, v6544, v6545, v6547, v6550,
                        v6551, v6552, v6553, v6554, v6555, v6556, v6557, v6558, v6559, v6560, v6561, v6562, v6563,
                        v6564, v6565, v6566, v6567, v6568, v6569, v6570, v6571, v6572, v6573, v6574, v6575,
                        lightGridSize);
                    v11130 = shadeDirectHitsResult.v11130;
                    v11131 = shadeDirectHitsResult.v11131;
                    v11132 = shadeDirectHitsResult.v11132;
                    v11133 = shadeDirectHitsResult.v11133;
                    v11134 = shadeDirectHitsResult.v11134;
                    v11135 = shadeDirectHitsResult.v11135;
                    v11136 = shadeDirectHitsResult.v11136;
                    v11137 = shadeDirectHitsResult.v11137;
                    v11138 = shadeDirectHitsResult.v11138;
                    v11139 = shadeDirectHitsResult.v11139;
                    v11140 = shadeDirectHitsResult.v11140;
                    v11141 = shadeDirectHitsResult.v11141;
                    v11142 = shadeDirectHitsResult.v11142;
                    v11143 = shadeDirectHitsResult.v11143;
                    v11144 = shadeDirectHitsResult.v11144;
                    v11145 = shadeDirectHitsResult.v11145;
                    v11146 = shadeDirectHitsResult.v11146;
                    v11147 = shadeDirectHitsResult.v11147;
                    v11148 = shadeDirectHitsResult.v11148;
                    v11149 = shadeDirectHitsResult.v11149;
                    v11150 = shadeDirectHitsResult.v11150;
                    v11151 = shadeDirectHitsResult.v11151;
                    v11152 = shadeDirectHitsResult.v11152;
                    v11153 = shadeDirectHitsResult.v11153;
                    v11154 = shadeDirectHitsResult.v11154;
                    v11155 = shadeDirectHitsResult.v11155;
                    v11156 = shadeDirectHitsResult.v11156;
                    v11157 = shadeDirectHitsResult.v11157;
                    v11158 = shadeDirectHitsResult.v11158;
                    v11159 = shadeDirectHitsResult.v11159;
                    v11160 = shadeDirectHitsResult.v11160;
                    v11161 = shadeDirectHitsResult.v11161;
                    v11162 = shadeDirectHitsResult.v11162;
                    v11163 = shadeDirectHitsResult.v11163;
                    v11164 = shadeDirectHitsResult.v11164;
                    v11165 = shadeDirectHitsResult.v11165;
                }
                float v11169 = mad(v800, v800, mad(v802, v802, (v804 * v804)));
                float v11170 = select(v2247, v11169, v804);
                float4 v11173 = asfloat(probeData.Load4((1896u + dataBias)));
                float v11179 = asfloat(probeData.Load((1864u + dataBias)));
                float3 v11182 = asfloat(probeData.Load3((2016u + dataBias)));
                float v11191 = saturate(mad(hitRadius, v11173.z, v11173.w)) * saturate(mad(hitRadius, v11173.x, v11173.y));
                float v11192 = select(v2247, v11191, v802);
                float v11193 = asfloat(v1929);
                float v11194 = v11191 * v11193;
                float v11195 = select(v2247, v11194, v800);
                float v11196 = asfloat(v11140);
                float v11198 = select(v2247, mad(v11182.x, v11194, v11196), v11196);
                float v11199 = asfloat(v11139);
                float v11201 = select(v2247, mad(v11182.y, v11194, v11199), v11199);
                float v11203 = select(v2247, mad(v11182.z, v11194, v11138), v11138);
                bool v11205 = and((v11179 > 0.0f), and((0u == hitTag), v1969));
                bool v11206 = select(v11205, v2399, true);

                uint v11315;
                float v11316;
                uint v11317, v11318, v11319, v11320, v11321, v11322;
                uint v11323, v11324, v11325, v11326;
                if (v11206)
                {
                    uint v11309 = asuint(v11170);
                    uint v11310 = asuint(v11195);
                    uint v11311 = asuint(v11198);
                    uint v11312 = asuint(v11201);
                    uint v11313 = asuint(v11203);
                    v11315 = hitTag;
                    v11316 = v11192;
                    v11317 = v11310;
                    v11318 = v11309;
                    v11319 = v1934;
                    v11320 = v11130;
                    v11321 = v11131;
                    v11322 = v11132;
                    v11323 = v11133;
                    v11324 = v11313;
                    v11325 = v11312;
                    v11326 = v11311;
                }
                else
                {
                    float v11208 = v11179 * v11192;
                    float v11209 = saturate(v1988);
                    float4 v11210 = constants0[139u];
                    float4 v11215 = constants0[141u];
                    float v11218 = mad(v11210.w, v824, v11210.y);
                    float4 v11219 = image40.SampleLevel(filter0, float2(mad(v11210.z, v815, v11210.x), v11218), 0.0f);
                    float v11224 = asfloat(probeData.Load((1868u + dataBias)));
                    float2 v11227 = asfloat(probeData.Load2((1888u + dataBias)));
                    float3 v11232 = asfloat(params1.Load3((1276u + (dispatchWords.y & 12u))));
                    float v11233 = v11232.x;
                    float v11234 = v11232.y;
                    float v11235 = v11232.z;
                    float4 v11238 = constants0[180u];
                    float v11242 = log2(saturate(mad(v811, v11227.x, v11227.y)));
                    precise float v11243 = v11224 * v11242;
                    precise float v11248 = v11209 * exp2(select((v11224 == 0.0f), 0.0f, v11243));
                    float v11250 = select((v11209 == 0.0f), 0.0f, v11248);
                    float v11251 = mad(v11219.z, v11208, v11238.w);
                    float v11252 = mad(v11219.y, v11208, v11238.z);
                    float v11253 = mad(v11219.x, v11208, v11238.y);
                    bool v11255 = and((v11215.z == -1.0f), select(v926, v769, true));

                    uint v11281, v11282;
                    if (v11255)
                    {
                        uint v11279 = asuint(v11219.x);
                        v11281 = 0x3f800000u;
                        v11282 = v11279;
                    }
                    else
                    {
                        float v11260 = v824 - v11215.y;
                        float v11261 = v815 - v11215.x;
                        float v11268 = mad(v11215.z, sqrt(mad(v11261, v11261, (v11260 * v11260))), (-v11215.w));
                        precise float v11269 = v11268 * rcp((1.0f - v11215.w));
                        float v11272 = saturate(select((v11268 == 0.0f), 0.0f, v11269));
                        float v11273 = mad(-2.0f, v11272, 3.0f);
                        uint v11274 = asuint(v11273);
                        uint v11277 = asuint(mad((v11272 * v11272), v11273, 0.0001f));
                        v11281 = v11277;
                        v11282 = v11274;
                    }
                    uint v11283 = asuint(v11208);
                    uint v11284 = asuint(v11219.y);
                    uint v11285 = asuint(v11219.z);
                    float v11294 = v11235 * (v11251 * asfloat(v6546));
                    float v11295 = (v11233 * (v11253 * asfloat(v6549))) * v11250;
                    uint v11296 = asuint(v11295);
                    float v11297 = (v11234 * (v11252 * asfloat(v6548))) * v11250;
                    uint v11298 = asuint(v11297);
                    float v11299 = v11294 * v11250;
                    uint v11300 = asuint(v11299);
                    float v11301 = asfloat(v11281);
                    uint v11303 = asuint(mad(v11295, v11301, v11198));
                    uint v11305 = asuint(mad(v11297, v11301, v11201));
                    uint v11307 = asuint(mad(v11299, v11301, v11203));
                    v11315 = v11300;
                    v11316 = v11294;
                    v11317 = v11281;
                    v11318 = v11298;
                    v11319 = v11296;
                    v11320 = v11282;
                    v11321 = v11284;
                    v11322 = v11285;
                    v11323 = v11283;
                    v11324 = v11307;
                    v11325 = v11305;
                    v11326 = v11303;
                }
                float v11327 = asfloat(v11326);
                float v11328 = asfloat(v532);
                float v11330 = select(v2247, mad(v11327, v11328, v6543), v6543);
                float v11331 = asfloat(v11325);
                float v11332 = asfloat(v531);
                float v11334 = select(v2247, mad(v11331, v11332, v6542), v6542);
                float v11335 = asfloat(v11324);
                float v11337 = select(v2247, mad(v11335, v530, v6541), v6541);
                uint v11338 = asuint(v11337);

                float v17337;
                uint v17338, v17339, v17340;
                float v17341, v17342;
                uint v17343, v17344;
                float v17345;
                uint v17346, v17347, v17348, v17349, v17350, v17351;
                uint v17352, v17353, v17354, v17355;
                float v17356;
                uint v17357, v17358, v17359, v17360, v17361, v17362;
                uint v17363, v17364, v17365, v17366, v17367, v17368;
                uint v17369, v17370, v17371, v17372, v17373, v17374;
                uint v17375, v17376, v17377;
                if ((lightingFlags & 0x00400020u) == 0u)
                {
                    v17337 = v530;
                    v17338 = v531;
                    v17339 = v532;
                    v17340 = v11338;
                    v17341 = v11334;
                    v17342 = v11330;
                    v17343 = v2107;
                    v17344 = v11315;
                    v17345 = v11316;
                    v17346 = v11317;
                    v17347 = v11318;
                    v17348 = v11319;
                    v17349 = v11320;
                    v17350 = v11321;
                    v17351 = v11322;
                    v17352 = v11323;
                    v17353 = v11134;
                    v17354 = v11135;
                    v17355 = v11136;
                    v17356 = v11137;
                    v17357 = v11324;
                    v17358 = v11325;
                    v17359 = v6546;
                    v17360 = v11326;
                    v17361 = v6548;
                    v17362 = v6549;
                    v17363 = v11141;
                    v17364 = v11142;
                    v17365 = v11143;
                    v17366 = v11144;
                    v17367 = v11145;
                    v17368 = v11146;
                    v17369 = v11147;
                    v17370 = v11148;
                    v17371 = v11149;
                    v17372 = v11150;
                    v17373 = v11151;
                    v17374 = v11152;
                    v17375 = v11153;
                    v17376 = v11154;
                    v17377 = v11155;
                }
                else
                {
                    ShadeFirstLayerResult shadeFirstLayerResult = shadeFirstLayer(
                        wave, dispatchWords, dataBias, v179, v288, v289, v290, v424, v426, exposure, v530,
                        needsUpdate, hitDistance, inactive, v634, v641, v644, v645, lightingFlags, v769, nearHit,
                        recordDescriptor, useRecordBias, lightRecords, v784, v798, v805, v811, v815, v816, v824, v836, v848, v904, v905,
                        v926, v1969, v1980, v2107, v2245, v2246, v2247, v2398, v2399, v3346, v4332, v6546, v6548,
                        v6549, lightGridSize, v11134, v11135, v11136, v11137, v11141, v11142, v11143, v11144,
                        v11145, v11146, v11147, v11148, v11149, v11150, v11151, v11152, v11153, v11154, v11155,
                        v11156, v11157, v11158, v11159, v11160, v11161, v11162, v11163, v11164, v11165, v11315,
                        v11316, v11317, v11318, v11319, v11320, v11321, v11322, v11323, v11324, v11325, v11326,
                        v11327, v11328, v11330, v11331, v11332, v11334, v11335, v11337, v11338, inv798);
                    v17337 = shadeFirstLayerResult.v17337;
                    v17338 = shadeFirstLayerResult.v17338;
                    v17339 = shadeFirstLayerResult.v17339;
                    v17340 = shadeFirstLayerResult.v17340;
                    v17341 = shadeFirstLayerResult.v17341;
                    v17342 = shadeFirstLayerResult.v17342;
                    v17343 = shadeFirstLayerResult.v17343;
                    v17344 = shadeFirstLayerResult.v17344;
                    v17345 = shadeFirstLayerResult.v17345;
                    v17346 = shadeFirstLayerResult.v17346;
                    v17347 = shadeFirstLayerResult.v17347;
                    v17348 = shadeFirstLayerResult.v17348;
                    v17349 = shadeFirstLayerResult.v17349;
                    v17350 = shadeFirstLayerResult.v17350;
                    v17351 = shadeFirstLayerResult.v17351;
                    v17352 = shadeFirstLayerResult.v17352;
                    v17353 = shadeFirstLayerResult.v17353;
                    v17354 = shadeFirstLayerResult.v17354;
                    v17355 = shadeFirstLayerResult.v17355;
                    v17356 = shadeFirstLayerResult.v17356;
                    v17357 = shadeFirstLayerResult.v17357;
                    v17358 = shadeFirstLayerResult.v17358;
                    v17359 = shadeFirstLayerResult.v17359;
                    v17360 = shadeFirstLayerResult.v17360;
                    v17361 = shadeFirstLayerResult.v17361;
                    v17362 = shadeFirstLayerResult.v17362;
                    v17363 = shadeFirstLayerResult.v17363;
                    v17364 = shadeFirstLayerResult.v17364;
                    v17365 = shadeFirstLayerResult.v17365;
                    v17366 = shadeFirstLayerResult.v17366;
                    v17367 = shadeFirstLayerResult.v17367;
                    v17368 = shadeFirstLayerResult.v17368;
                    v17369 = shadeFirstLayerResult.v17369;
                    v17370 = shadeFirstLayerResult.v17370;
                    v17371 = shadeFirstLayerResult.v17371;
                    v17372 = shadeFirstLayerResult.v17372;
                    v17373 = shadeFirstLayerResult.v17373;
                    v17374 = shadeFirstLayerResult.v17374;
                    v17375 = shadeFirstLayerResult.v17375;
                    v17376 = shadeFirstLayerResult.v17376;
                    v17377 = shadeFirstLayerResult.v17377;
                }
                bool v17383 = select(inactive, false, and(v768, and(v767, (!v761))));
                bool v17385 = and(nearHit, select(v926, v17383, (!or(inactive, v761))));

                float v17427;
                uint v17428, v17429, v17430, v17431;
                float v17432, v17433;
                if (and(needsUpdate, v17385))
                {
                    v17427 = v17337;
                    v17428 = v17338;
                    v17429 = v17339;
                    v17430 = v1929;
                    v17431 = v17340;
                    v17432 = v17341;
                    v17433 = v17342;
                }
                else
                {
                    bool v17390 = and(nearHit, select(v926, v1980, (!inactive)));
                    bool v17391 = and(needsUpdate, v17390);
                    float v17392 = 1.0f - v11193;
                    uint4 v17393 = roots[2u];
                    float3 v17398 = asfloat(params3.Load3((328u + ((v17393.y >> 4u) & 12u))));
                    float v17406 = v17398.z + -1.0f;
                    uint v17408 = asuint(select(v17391, v17406, v11193));
                    float v17409 = mad((v17398.x + -1.0f), v17392, 1.0f);
                    uint v17411 = asuint(select(v17391, v17409, asfloat(v17338)));
                    float v17412 = mad((v17398.y + -1.0f), v17392, 1.0f);
                    uint v17414 = asuint(select(v17391, v17412, asfloat(v17339)));
                    float v17415 = mad(v17406, v17392, 1.0f);
                    float v17416 = select(v17391, v17415, v17337);
                    float v17418 = select(v17391, (v17409 * v17342), v17342);
                    float v17420 = select(v17391, (v17412 * v17341), v17341);
                    float v17421 = asfloat(v17340);
                    uint v17424 = asuint(select(v17391, (v17415 * v17421), v17421));
                    v17427 = v17416;
                    v17428 = v17411;
                    v17429 = v17414;
                    v17430 = v17408;
                    v17431 = v17424;
                    v17432 = v17420;
                    v17433 = v17418;
                }
                v17516 = v17427;
                v17517 = v17428;
                v17518 = v17429;
                v17519 = v17430;
                v17520 = v17431;
                v17521 = v17432;
                v17522 = v17433;
                v17523 = v17343;
                v17524 = v17344;
                v17525 = v17345;
                v17526 = v17346;
                v17527 = v17347;
                v17528 = v17348;
                v17529 = v17349;
                v17530 = v17350;
                v17531 = v17351;
                v17532 = v17352;
                v17533 = v17353;
                v17534 = v17354;
                v17535 = v17355;
                v17536 = v17356;
                v17537 = v17357;
                v17538 = v17358;
                v17539 = v17359;
                v17540 = v17360;
                v17541 = v17361;
                v17542 = v17362;
                v17543 = v17363;
                v17544 = v17364;
                v17545 = v17365;
                v17546 = v17366;
                v17547 = v17367;
                v17548 = v17368;
                v17549 = v17369;
                v17550 = v17370;
                v17551 = v17371;
                v17552 = v17372;
                v17553 = v17373;
                v17554 = v17374;
                v17555 = v17375;
                v17556 = v17376;
                v17557 = v17377;
            }

            // Continue with the next lighting contribution.
            uint v17558 = asuint(v811);
            uint v17559 = asuint(v815);
            uint v17560 = asuint(v824);
            bool v17562 = (probeFlags & 0x00400020u) == 0u;
            bool v17563 = or(inactive, v769);
            bool v17564 = select(nearHit, v17563, true);
            bool v17565 = select(v926, v17564, true);
            bool v17566 = or(v17562, v17565);
            uint v17577 = uint(anyInProbe(wave, 76u, (!v17566)));

            uint v23470;
            float v23471, v23472, v23473;
            uint v23474;
            float v23475, v23476;
            uint v23477, v23478, v23479;
            float v23480, v23481, v23482;
            uint v23483, v23484, v23485, v23486;
            float v23487;
            uint v23488;
            float v23489, v23490;
            uint v23491, v23492;
            float v23493;
            uint v23494, v23495, v23496, v23497, v23498, v23499;
            uint v23500, v23501, v23502, v23503;
            float v23504;
            uint v23505, v23506, v23507, v23508, v23509, v23510;
            uint v23511, v23512, v23513, v23514, v23515, v23516;
            uint v23517, v23518, v23519, v23520, v23521;
            if (v17577 == 0u)
            {
                v23470 = v766;
                v23471 = v424;
                v23472 = v426;
                v23473 = v290;
                v23474 = v911;
                v23475 = hitDistance;
                v23476 = v634;
                v23477 = v17558;
                v23478 = v17559;
                v23479 = v17560;
                v23480 = v288;
                v23481 = v289;
                v23482 = v17516;
                v23483 = v17517;
                v23484 = v17518;
                v23485 = v631;
                v23486 = v17519;
                v23487 = v848;
                v23488 = v17520;
                v23489 = v17521;
                v23490 = v17522;
                v23491 = v17523;
                v23492 = v17524;
                v23493 = v17525;
                v23494 = v17526;
                v23495 = v17527;
                v23496 = v17528;
                v23497 = v17529;
                v23498 = v17530;
                v23499 = v17531;
                v23500 = v17532;
                v23501 = v17533;
                v23502 = v17534;
                v23503 = v17535;
                v23504 = v17536;
                v23505 = v17537;
                v23506 = v17538;
                v23507 = v17539;
                v23508 = v17540;
                v23509 = v17541;
                v23510 = v17542;
                v23511 = v17543;
                v23512 = v17544;
                v23513 = v17545;
                v23514 = v17546;
                v23515 = v17547;
                v23516 = v17548;
                v23517 = v17549;
                v23518 = v17550;
                v23519 = v17551;
                v23520 = v17552;
                v23521 = v17553;
            }
            else
            {
                ShadeSecondLayerResult shadeSecondLayerResult = shadeSecondLayer(
                    wave, dispatchWords, v179, v288, v289, v290, v424, v426, exposure, hitDistance, inactive,
                    v631, v634, v639, v641, v644, v645, v646, probeFlags, v766, v769, nearHit, recordDescriptor, useRecordBias,
                    lightRecords, v798, v805, v811, v815, v816, v824, v835, v836, v848, v902, v903, v904, v905,
                    v926, lightGridSize, inv798, v17516, v17517, v17518, v17519, v17520, v17521, v17522,
                    v17523, v17524, v17525, v17526, v17527, v17528, v17529, v17530, v17531, v17532, v17533,
                    v17534, v17535, v17536, v17537, v17538, v17539, v17540, v17541, v17542, v17543, v17544,
                    v17545, v17546, v17547, v17548, v17549, v17550, v17551, v17552, v17553, v17554, v17555,
                    v17556, v17557, v17558, v17559, v17560, v17562, v17563, v17564, v17565, v17566);
                v23470 = shadeSecondLayerResult.v23470;
                v23471 = shadeSecondLayerResult.v23471;
                v23472 = shadeSecondLayerResult.v23472;
                v23473 = shadeSecondLayerResult.v23473;
                v23474 = shadeSecondLayerResult.v23474;
                v23475 = shadeSecondLayerResult.v23475;
                v23476 = shadeSecondLayerResult.v23476;
                v23477 = shadeSecondLayerResult.v23477;
                v23478 = shadeSecondLayerResult.v23478;
                v23479 = shadeSecondLayerResult.v23479;
                v23480 = shadeSecondLayerResult.v23480;
                v23481 = shadeSecondLayerResult.v23481;
                v23482 = shadeSecondLayerResult.v23482;
                v23483 = shadeSecondLayerResult.v23483;
                v23484 = shadeSecondLayerResult.v23484;
                v23485 = shadeSecondLayerResult.v23485;
                v23486 = shadeSecondLayerResult.v23486;
                v23487 = shadeSecondLayerResult.v23487;
                v23488 = shadeSecondLayerResult.v23488;
                v23489 = shadeSecondLayerResult.v23489;
                v23490 = shadeSecondLayerResult.v23490;
                v23491 = shadeSecondLayerResult.v23491;
                v23492 = shadeSecondLayerResult.v23492;
                v23493 = shadeSecondLayerResult.v23493;
                v23494 = shadeSecondLayerResult.v23494;
                v23495 = shadeSecondLayerResult.v23495;
                v23496 = shadeSecondLayerResult.v23496;
                v23497 = shadeSecondLayerResult.v23497;
                v23498 = shadeSecondLayerResult.v23498;
                v23499 = shadeSecondLayerResult.v23499;
                v23500 = shadeSecondLayerResult.v23500;
                v23501 = shadeSecondLayerResult.v23501;
                v23502 = shadeSecondLayerResult.v23502;
                v23503 = shadeSecondLayerResult.v23503;
                v23504 = shadeSecondLayerResult.v23504;
                v23505 = shadeSecondLayerResult.v23505;
                v23506 = shadeSecondLayerResult.v23506;
                v23507 = shadeSecondLayerResult.v23507;
                v23508 = shadeSecondLayerResult.v23508;
                v23509 = shadeSecondLayerResult.v23509;
                v23510 = shadeSecondLayerResult.v23510;
                v23511 = shadeSecondLayerResult.v23511;
                v23512 = shadeSecondLayerResult.v23512;
                v23513 = shadeSecondLayerResult.v23513;
                v23514 = shadeSecondLayerResult.v23514;
                v23515 = shadeSecondLayerResult.v23515;
                v23516 = shadeSecondLayerResult.v23516;
                v23517 = shadeSecondLayerResult.v23517;
                v23518 = shadeSecondLayerResult.v23518;
                v23519 = shadeSecondLayerResult.v23519;
                v23520 = shadeSecondLayerResult.v23520;
                v23521 = shadeSecondLayerResult.v23521;
            }

            uint v23542;
            float v23543, v23544;
            if ((probeFlags & 64u) == 0u)
            {
                v23542 = v23488;
                v23543 = v23489;
                v23544 = v23490;
            }
            else
            {
                bool v23535 = or((abs(asfloat(v526)) > 0.0f), or((abs(v527) > 0.0f), (abs(v528) > 0.0f)));
                bool v23536 = and(and(nearHit, (!inactive)), v23535);
                float v23537 = select(v23536, v528, v23490);
                float v23538 = select(v23536, v527, v23489);
                uint v23539 = select(v23536, v526, v23488);
                v23542 = v23539;
                v23543 = v23538;
                v23544 = v23537;
            }
            v23547 = v23470;
            v23548 = v23471;
            v23549 = v23472;
            v23550 = v23473;
            v23551 = v23474;
            v23552 = v23475;
            v23553 = v23476;
            v23554 = v23477;
            v23555 = v23478;
            v23556 = v23479;
            v23557 = v23480;
            v23558 = v23481;
            v23559 = v23482;
            v23560 = v23483;
            v23561 = v23484;
            v23562 = v23485;
            v23563 = v23486;
            v23564 = v23487;
            v23565 = v23542;
            v23566 = v23543;
            v23567 = v23544;
            v23568 = v23491;
            v23569 = v23492;
            v23570 = v23493;
            v23571 = v23494;
            v23572 = v23495;
            v23573 = v23496;
            v23574 = v23497;
            v23575 = v23498;
            v23576 = v23499;
            v23577 = v23500;
            v23578 = v23501;
            v23579 = v23502;
            v23580 = v23503;
            v23581 = v23504;
            v23582 = v23505;
            v23583 = v23506;
            v23584 = v23507;
            v23585 = v23508;
            v23586 = v23509;
            v23587 = v23510;
            v23588 = v23511;
            v23589 = v23512;
            v23590 = v23513;
            v23591 = v23514;
            v23592 = v23515;
            v23593 = v23516;
            v23594 = v23517;
            v23595 = v23518;
            v23596 = v23519;
            v23597 = v23520;
            v23598 = v23521;
        }

        // Resolve the far contribution and environment.
        bool v23599 = or(nearHit, inactive);
        bool v23600 = !v23599;

        uint v29126;
        float v29127, v29128;
        if ((hitClasses & 2u) == 0u)
        {
            v29126 = v23565;
            v29127 = v23566;
            v29128 = v23567;
        }
        else
        {
            ShadeFarHitsResult shadeFarHitsResult = shadeFarHits(
                wave, dispatchWords, v179, exposure, v527, v528, inactive, v644, v645, lightingFlags, v761,
                recordDescriptor, useRecordBias, lightRecords, lightGridSize, v23547, v23548, v23549, v23550, v23551, v23552,
                v23553, v23554, v23555, v23556, v23557, v23558, v23559, v23560, v23561, v23562, v23563,
                v23564, v23565, v23566, v23567, v23568, v23569, v23570, v23571, v23572, v23573, v23574,
                v23575, v23576, v23577, v23578, v23579, v23580, v23581, v23582, v23583, v23584, v23585,
                v23586, v23587, v23588, v23589, v23590, v23591, v23592, v23593, v23594, v23595, v23596,
                v23597, v23598, v23599, v23600);
            v29126 = shadeFarHitsResult.v29126;
            v29127 = shadeFarHitsResult.v29127;
            v29128 = shadeFarHitsResult.v29128;
        }
        v29131 = v29126;
        v29132 = v29127;
        v29133 = v29128;
    }

    // Scale the result once. Mirror the four edges and corners around the
    // 8x8 interior to fill the complete 10x10 octahedral tile.
    float outputScale = asfloat(params0.Load(12u + exposureOffset));
    float red = outputScale * v29133;
    float blue = outputScale * asfloat(v29131);
    float green = outputScale * v29132;
    float4 radiance = float4(red, green, blue, 0.0f);
    probeAtlas[uint2(texelX, texelY)] = radiance;
    if (localX == 0u)
    {
        probeAtlas[uint2(tileX, atlasY + (7u - localY))] = radiance;
        if (localY == 0u)
            probeAtlas[uint2(atlasX + 8u, atlasY + 8u)] = radiance;
        if (localY == 7u)
            probeAtlas[uint2(atlasX + 8u, tileY)] = radiance;
    }
    if (localY == 0u)
        probeAtlas[uint2(atlasX + (localX ^ 7u), tileY)] = radiance;
    if (localX == 7u)
    {
        probeAtlas[uint2(atlasX + 8u, atlasY + (7u - localY))] = radiance;
        if (localY == 7u)
            probeAtlas[uint2(tileX, tileY)] = radiance;
        if (localY == 0u)
            probeAtlas[uint2(tileX, atlasY + 8u)] = radiance;
    }
    if (localY == 7u)
        probeAtlas[uint2(atlasX + (localX ^ 7u), atlasY + 8u)] = radiance;

    if (probeLeader)
    {
        // The decision to publish a nonzero score belongs to lane zero.
        uint encodedScore = 0u;
        if (needsUpdate)
        {
            uint score = sharedWords[199] + sharedWords[200];
            encodedScore = uint(255.0f * saturate(0.0625f * float(score)));
        }
        updateScores[min(atlasIndex, 0x07ffffffu)] = asfloat(encodedScore).xxxx;
    }
}
