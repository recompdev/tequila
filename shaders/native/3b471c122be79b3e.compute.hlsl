// 3b471c122be79b3e, compute. Frustum and hierarchical depth culling with atomic list append.
// BINDS: 2b5799969c905409
// Numbered temporaries follow the packed form-zero SSA values for comparison.
// The dispatches logged in the game hold 530 groups at most, so their time is the length
// of the chain of reads. Reads that do not need each other's results start together.
// Build: dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Fo 3b471c122be79b3e.compute.dxil shaders/native/3b471c122be79b3e.compute.hlsl
SamplerState pointSampler : register(s0);
cbuffer Roots : register(b0) { uint4 roots[3]; }
ByteAddressBuffer viewOffsets : register(t253, space1);
ByteAddressBuffer viewData : register(t128, space1);
ByteAddressBuffer viewKinds : register(t255, space1);
RWByteAddressBuffer counters : register(u0, space2);
RWBuffer<float4> visible : register(u1, space2);
ByteAddressBuffer drawData : register(t129, space1);
Texture2D<float4> hierarchy : register(t0, space2);

// Descriptor interpretation is selected by the title's view table.
ByteAddressBuffer rawView(uint slot) { ByteAddressBuffer b = ResourceDescriptorHeap[slot]; return b; }
struct Page { uint4 data[4096]; };
ConstantBuffer<Page> constantView(uint slot) { ConstantBuffer<Page> b = ResourceDescriptorHeap[slot]; return b; }

// Normal transforms are three aligned rows. Keep scalar offset clamping
// at the raw-view ceiling, including 32-bit address wrap. A constant-view
// row can straddle two registers when the instance stride is unaligned.
struct Transform { uint4 a, b, c; };

Transform loadTransform(uint slot, bool raw, uint bias, uint at)
{
    Transform m;
    [branch] if (raw) {
        ByteAddressBuffer data = ResourceDescriptorHeap[slot];
        uint limit = 0x7fffffc0u - bias;
        [branch] if (at <= limit && limit - at >= 44u) {
            m.a = data.Load4(at + bias);
            m.b = data.Load4(at + bias + 16);
            m.c = data.Load4(at + bias + 32);
        } else {
            [unroll] for (uint i = 0; i < 4; ++i) {
                m.a[i] = data.Load(min(at + i * 4, limit) + bias);
                m.b[i] = data.Load(min(at + i * 4 + 16, limit) + bias);
                m.c[i] = data.Load(min(at + i * 4 + 32, limit) + bias);
            }
        }
    } else {
        ConstantBuffer<Page> data = ResourceDescriptorHeap[slot];
        m.a = data.data[at >> 4];
        m.b = data.data[(at + 16) >> 4];
        m.c = data.data[(at + 32) >> 4];
        uint start = (at >> 2) & 3;
        if (start != 0) {
            uint4 tail = data.data[(at + 48) >> 4];
            if (start == 1) {
                m.a = uint4(m.a.yzw, m.b.x);
                m.b = uint4(m.b.yzw, m.c.x);
                m.c = uint4(m.c.yzw, tail.x);
            } else if (start == 2) {
                m.a = uint4(m.a.zw, m.b.xy);
                m.b = uint4(m.b.zw, m.c.xy);
                m.c = uint4(m.c.zw, tail.xy);
            } else {
                m.a = uint4(m.a.w, m.b.xyz);
                m.b = uint4(m.b.w, m.c.xyz);
                m.c = uint4(m.c.w, tail.xyz);
            }
        }
    }
    return m;
}

// The rows both visibility tests read: world to view, projection, world to clip.
struct View
{
    uint3 view0, view1, view2, view3;
    uint2 proj0;
    uint3 proj1, proj2, proj3;
    uint proj4;
    uint4 clip0, clip1, clip2, clip3;
};

View loadView(uint viewBias)
{
    View v;
    v.view0 = viewData.Load3(12u + viewBias);
    v.view1 = viewData.Load3(28u + viewBias);
    v.view2 = viewData.Load3(44u + viewBias);
    v.view3 = viewData.Load3(60u + viewBias);
    v.proj0 = viewData.Load2(76u + viewBias);
    v.proj1 = viewData.Load3(88u + viewBias);
    v.proj2 = viewData.Load3(104u + viewBias);
    v.proj3 = viewData.Load3(120u + viewBias);
    v.proj4 = viewData.Load(136u + viewBias);
    v.clip0 = viewData.Load4(140u + viewBias);
    v.clip1 = viewData.Load4(156u + viewBias);
    v.clip2 = viewData.Load4(172u + viewBias);
    v.clip3 = viewData.Load4(188u + viewBias);
    return v;
}

// Texels in the order a gather returns them.
float4 quadLoads(int x0, int x1, int y0, int y1, uint mip)
{
    return float4(hierarchy.Load(int3(x0, y1, mip)).x, hierarchy.Load(int3(x1, y1, mip)).x,
                  hierarchy.Load(int3(x1, y0, mip)).x, hierarchy.Load(int3(x0, y0, mip)).x);
}

float quadMin(float previous, float4 z, int2 count)
{
    float bottom = min(count.y > 1 ? z.x : previous, all(count > 1) ? z.y : previous);
    float top = min(count.x > 1 ? z.z : previous, z.w);
    return min(min(previous, bottom), top);
}

// Four 2x2 footprints share one mip query and texel origin. Ask for all of them
// before using any: a footprint more than two texels wide or high then waits for
// the card once, not once a quad. Gather only complete, interior level-zero quads.
// Center on the corner between texels so sampler addressing and subtexel
// quantization cannot move the footprint.
float minDepth(int2 count, float2 uv, float lod)
{
    if (any(count <= 0)) return 1;
    uint mip = uint(round(max(lod, 0)));
    uint2 size;
    uint levels;
    hierarchy.GetDimensions(mip, size.x, size.y, levels);
    precise float2 base = floor(mad(uv, float2(size), -0.5f));
    float2 last = float2(size) - 1;
    int2 lo = int2(min(max(base, 0), last)), hi = int2(min(max(base + 1, 0), last));
    int2 lo2 = int2(min(max(base + 2, 0), last)), hi2 = int2(min(max(base + 3, 0), last));
    bool wide = any(count > 2);
    float4 near, right = 1, below = 1, corner = 1;
    [branch] if (mip == 0 && all(hi > lo) && all(hi2 > lo2)) {
        [branch] if (wide) {
            right = hierarchy.GatherRed(pointSampler, float2(hi2.x, hi.y) / float2(size));
            below = hierarchy.GatherRed(pointSampler, float2(hi.x, hi2.y) / float2(size));
            corner = hierarchy.GatherRed(pointSampler, float2(hi2) / float2(size));
        }
        near = hierarchy.GatherRed(pointSampler, float2(hi) / float2(size));
    } else {
        [branch] if (wide) {
            right = quadLoads(lo2.x, hi2.x, lo.y, hi.y, mip);
            below = quadLoads(lo.x, hi.x, lo2.y, hi2.y, mip);
            corner = quadLoads(lo2.x, hi2.x, lo2.y, hi2.y, mip);
        }
        near = quadLoads(lo.x, hi.x, lo.y, hi.y, mip);
    }
    float z = quadMin(1, near, count);
    if (count.x > 2) z = quadMin(z, right, count - int2(2, 0));
    if (count.y > 2) z = quadMin(z, below, count - int2(0, 2));
    if (all(count > 2)) z = quadMin(z, corner, count - 2);
    return z;
}

// All four draw paths project the same eight corners. Preserve the
// packed MAD order, including the conservative near-plane fallback.
bool depthVisibility(float centerX, float centerY, float centerZ, float radius, View v, uint flags)
{
    // Only draws with the depth test may read the depth size: a root view has no bounds.
    float2 v1630 = asfloat(drawData.Load2(68u + (flags & 12u)));
    float4 v1469 = asfloat(v.clip0);
    float4 v1475 = asfloat(v.clip1);
    float4 v1481 = asfloat(v.clip2);
    float4 v1487 = asfloat(v.clip3);
    precise float v1492 = (centerX - radius);
    precise float v1493 = (radius + centerX);
    precise float v1494 = (centerY - radius);
    precise float v1495 = (radius + centerZ);
    precise float v1496 = (radius + centerY);
    precise float v1497 = (centerZ - radius);
    precise float v1498 = (v1469.w * v1492);
    precise float v1499 = (v1469.w * v1493);
    precise float v1500 = (v1469.z * v1492);
    precise float v1501 = (v1469.z * v1493);
    precise float v1502 = mad(v1475.w, v1494, v1498);
    precise float v1503 = mad(v1475.w, v1494, v1499);
    precise float v1504 = mad(v1475.w, v1496, v1498);
    precise float v1505 = mad(v1475.z, v1494, v1500);
    precise float v1506 = mad(v1475.w, v1496, v1499);
    precise float v1510 = mad(v1475.z, v1494, v1501);
    precise float v1512 = (v1487.w + mad(v1481.w, v1497, v1502));
    precise float v1514 = (v1487.w + mad(v1481.w, v1497, v1503));
    precise float v1515 = (v1487.w + mad(v1481.w, v1497, v1504));
    precise float v1516 = mad(v1475.z, v1496, v1500);
    precise float v1517 = (1.0f / v1512);
    precise float v1518 = (v1487.z + mad(v1481.z, v1497, v1505));
    precise float v1519 = (v1487.w + mad(v1481.w, v1497, v1506));
    precise float v1523 = (1.0f / v1514);
    precise float v1524 = mad(v1475.z, v1496, v1501);
    precise float v1526 = (v1487.w + mad(v1481.w, v1495, v1502));
    precise float v1527 = (v1487.w + mad(v1481.w, v1495, v1503));
    precise float v1528 = (v1487.z + mad(v1481.z, v1497, v1510));
    precise float v1529 = (1.0f / v1515);
    precise float v1532 = select((v1518 == 0.0f), 0.0f, (v1518 * v1517));
    precise float v1535 = (v1487.z + mad(v1481.z, v1497, v1516));
    precise float v1536 = (1.0f / v1519);
    precise float v1539 = select((v1528 == 0.0f), 0.0f, (v1528 * v1523));
    precise float v1541 = (v1487.z + mad(v1481.z, v1497, v1524));
    precise float v1544 = select((v1535 == 0.0f), 0.0f, (v1535 * v1529));
    precise float v1549 = (1.0f / v1526);
    precise float v1552 = select((v1541 == 0.0f), 0.0f, (v1541 * v1536));
    precise float v1553 = select((v1518 <= v1512), v1532, 1.0f);
    precise float v1554 = select((v1528 <= v1514), v1539, 1.0f);
    precise float v1558 = (v1487.z + mad(v1481.z, v1495, v1510));
    precise float v1559 = (1.0f / v1527);
    precise float v1560 = (v1487.z + mad(v1481.z, v1495, v1505));
    precise float v1562 = (v1487.w + mad(v1481.w, v1495, v1504));
    precise float v1565 = (v1487.w + mad(v1481.w, v1495, v1506));
    precise float v1566 = select((v1535 <= v1515), v1544, 1.0f);
    precise float v1567 = select((v1541 <= v1519), v1552, 1.0f);
    precise float v1572 = select((v1560 == 0.0f), 0.0f, (v1560 * v1549));
    precise float v1573 = (1.0f / v1562);
    precise float v1577 = select((v1558 == 0.0f), 0.0f, (v1558 * v1559));
    precise float v1578 = (v1487.z + mad(v1481.z, v1495, v1516));
    precise float v1580 = (1.0f / v1565);
    precise float v1581 = (v1487.z + mad(v1481.z, v1495, v1524));
    precise float v1584 = select((v1578 == 0.0f), 0.0f, (v1578 * v1573));
    precise float v1586 = select((v1560 <= v1526), v1572, 1.0f);
    precise float v1587 = select((v1558 <= v1527), v1577, 1.0f);
    precise float v1589 = max(max(max(max(max(max(v1553, -1.0f), v1554), v1566), v1567), v1586), v1587);
    precise float v1592 = select((v1581 == 0.0f), 0.0f, (v1581 * v1580));
    precise float v1594 = select((v1578 <= v1562), v1584, 1.0f);
    precise float v1595 = select((v1581 <= v1565), v1592, 1.0f);
    precise float v1597 = max(max(v1589, v1594), v1595);
    if (1.0f > v1597) {
        precise float v1601 = (v1469.x * v1492);
        precise float v1602 = (v1469.y * v1492);
        precise float v1603 = (v1469.x * v1493);
        precise float v1604 = (v1469.y * v1493);
        precise float v1605 = mad(v1475.x, v1494, v1601);
        precise float v1606 = mad(v1475.y, v1494, v1602);
        precise float v1607 = mad(v1475.x, v1496, v1601);
        precise float v1610 = mad(v1475.y, v1496, v1602);
        precise float v1612 = (v1487.x + mad(v1481.x, v1497, v1605));
        precise float v1613 = (v1487.y + mad(v1481.y, v1497, v1606));
        precise float v1617 = select((v1612 == 0.0f), 0.0f, (v1612 * v1517));
        precise float v1620 = select((v1613 == 0.0f), 0.0f, (v1613 * v1517));
        precise float v1621 = mad(v1475.x, v1494, v1603);
        precise float v1622 = mad(v1475.y, v1494, v1604);
        precise float v1623 = mad(v1475.x, v1496, v1603);
        precise float v1624 = mad(v1475.y, v1496, v1604);
        precise float v1633 = (v1487.x + mad(v1481.x, v1497, v1607));
        precise float v1634 = (v1487.x + mad(v1481.x, v1497, v1621));
        precise float v1635 = (v1487.y + mad(v1481.y, v1497, v1622));
        precise float v1640 = select((v1633 == 0.0f), 0.0f, (v1633 * v1529));
        precise float v1643 = select((v1634 == 0.0f), 0.0f, (v1634 * v1523));
        precise float v1646 = select((v1635 == 0.0f), 0.0f, (v1635 * v1523));
        precise float v1650 = (v1487.x + mad(v1481.x, v1495, v1607));
        precise float v1651 = (v1487.y + mad(v1481.y, v1497, v1610));
        precise float v1654 = select((v1651 == 0.0f), 0.0f, (v1651 * v1529));
        precise float v1659 = (v1487.x + mad(v1481.x, v1497, v1623));
        precise float v1660 = (v1487.y + mad(v1481.y, v1497, v1624));
        precise float v1661 = (v1487.y + mad(v1481.y, v1495, v1624));
        precise float v1664 = select((v1659 == 0.0f), 0.0f, (v1659 * v1536));
        precise float v1667 = select((v1660 == 0.0f), 0.0f, (v1660 * v1536));
        precise float v1668 = (v1487.x + mad(v1481.x, v1495, v1605));
        precise float v1669 = (v1487.y + mad(v1481.y, v1495, v1606));
        precise float v1670 = (v1487.y + mad(v1481.y, v1495, v1622));
        precise float v1673 = select((v1661 == 0.0f), 0.0f, (v1661 * v1580));
        precise float v1676 = select((v1668 == 0.0f), 0.0f, (v1668 * v1549));
        precise float v1679 = select((v1669 == 0.0f), 0.0f, (v1669 * v1549));
        precise float v1680 = (v1487.x + mad(v1481.x, v1495, v1621));
        precise float v1683 = select((v1670 == 0.0f), 0.0f, (v1670 * v1559));
        precise float v1685 = (v1487.x + mad(v1481.x, v1495, v1623));
        precise float v1690 = select((v1680 == 0.0f), 0.0f, (v1680 * v1559));
        precise float v1691 = (v1487.y + mad(v1481.y, v1495, v1610));
        precise float v1694 = select((v1650 == 0.0f), 0.0f, (v1650 * v1573));
        precise float v1700 = select((v1685 == 0.0f), 0.0f, (v1685 * v1580));
        precise float v1703 = select((v1691 == 0.0f), 0.0f, (v1691 * v1573));
        precise float v1714 = max(max(max(max(max(max(v1620, -1.0f), v1646), v1654), v1667), v1679), v1683);
        precise float v1721 = min(min(min(min(min(min(v1620, 1.0f), v1646), v1654), v1667), v1679), v1683);
        precise float v1725 = min(min(min(min(min(min(v1617, 1.0f), v1643), v1640), v1664), v1676), v1690);
        precise float v1728 = max(max(max(max(max(max(v1617, -1.0f), v1643), v1640), v1664), v1676), v1690);
        precise float v1731 = mad(max(max(v1714, v1703), v1673), -0.5f, 0.5f);
        precise float v1737 = exp2(floor(log2((v1630.x * 0.5f))));
        precise float v1738 = mad(min(min(v1721, v1703), v1673), -0.5f, 0.5f);
        precise float v1739 = mad(min(min(v1725, v1694), v1700), 0.5f, 0.5f);
        precise float v1740 = mad(max(max(v1728, v1694), v1700), 0.5f, 0.5f);
        precise float v1741 = exp2(floor(log2((v1630.y * 0.5f))));
        precise float v1744 = select((v1739 == 0.0f), 0.0f, (v1737 * v1739));
        precise float v1747 = select((v1740 == 0.0f), 0.0f, (v1737 * v1740));
        precise float v1750 = select((v1731 == 0.0f), 0.0f, (v1741 * v1731));
        precise float v1753 = select((v1738 == 0.0f), 0.0f, (v1741 * v1738));
        precise float v1754 = floor(v1744);
        precise float v1755 = ceil(v1747);
        precise float v1756 = floor(v1750);
        precise float v1757 = ceil(v1753);
        precise float v1764 = max(0.0f, (-1.0f + ceil(log2(max((v1755 - v1754), (v1757 - v1756))))));
        precise float v1766 = max(0.0f, (-1.0f + v1764));
        precise float v1768 = exp2((-v1766));
        uint v1777 = uint(int(floor((v1768 * v1754))));
        uint v1778 = uint(int(floor((v1768 * v1756))));
        uint v1781 = (uint(int(ceil((v1768 * v1755)))) - v1777);
        uint v1782 = (uint(int(ceil((v1768 * v1757)))) - v1778);
        uint v1805, v1806, v1808, v1809;
        precise float v1807, v1810;
        if ((int(4u) < int(v1782)) | (int(4u) < int(v1781))) {
            precise float v1789 = exp2((-v1764));
            uint v1798 = uint(int(floor((v1789 * v1754))));
            uint v1799 = uint(int(floor((v1789 * v1756))));
            v1805 = (uint(int(ceil((v1789 * v1755)))) - v1798);
            v1806 = (uint(int(ceil((v1789 * v1757)))) - v1799);
            v1807 = v1789;
            v1808 = v1798;
            v1809 = v1799;
            v1810 = v1764;
        } else {
            v1805 = v1781;
            v1806 = v1782;
            v1807 = v1768;
            v1808 = v1777;
            v1809 = v1778;
            v1810 = v1766;
        }
        bool v1812 = (v1807 == 0.0f);
        precise float v1813 = select(v1812, 0.0f, (v1807 * v1737));
        precise float v1815 = select(v1812, 0.0f, (v1807 * v1741));
        precise float v1821 = (0.5f + float(int(v1808)));
        precise float v1822 = (0.5f + float(int(v1809)));
        precise float v1828 = select((v1821 == 0.0f), 0.0f, (v1821 * (1.0f / floor(v1813))));
        precise float v1831 = select((v1822 == 0.0f), 0.0f, (v1822 * (1.0f / floor(v1815))));
        precise float v2051 = minDepth(int2(v1805, v1806), float2(v1828, v1831), v1810);
        return v1597 >= v2051;
    }
    return true;
}

bool insideFrustum(float centerX, float centerY, float centerZ, float radius, View v)
{
    if (!(0.0f < radius)) return false;
    // Test the four side planes, stopping at the first rejection.
    float2 v1307 = asfloat(v.proj0);
    float3 v1311 = asfloat(v.proj1);
    float3 v1316 = asfloat(v.proj2);
    precise float v1321 = asfloat(v.proj4);
    float3 v1324 = asfloat(v.proj3);
    float3 v1329 = asfloat(v.view0);
    float3 v1334 = asfloat(v.view1);
    float3 v1339 = asfloat(v.view2);
    float3 v1344 = asfloat(v.view3);
    precise float v1348 = (v1311.x + v1307.x);
    precise float v1349 = (v1316.x + v1311.y);
    precise float v1350 = (v1321 + v1324.y);
    precise float v1351 = (v1324.x + v1316.y);
    precise float v1365 = rsqrt(mad(v1351, v1351, mad(v1350, v1350, mad(v1348, v1348, (v1349 * v1349)))));
    precise float v1366 = (v1344.y + mad(v1339.y, centerZ, mad(v1334.y, centerY, (v1329.y * centerX))));
    precise float v1369 = select((v1349 == 0.0f), 0.0f, (v1365 * v1349));
    precise float v1370 = (v1344.x + mad(v1339.x, centerZ, mad(v1334.x, centerY, (v1329.x * centerX))));
    precise float v1373 = select((v1348 == 0.0f), 0.0f, (v1365 * v1348));
    precise float v1376 = select((v1351 == 0.0f), 0.0f, (v1365 * v1351));
    precise float v1379 = (v1344.z + mad(v1339.z, centerZ, mad(v1334.z, centerY, (v1329.z * centerX))));
    precise float v1382 = (-radius);
    bool v1383 = (mad(v1379, v1376, mad(v1365, v1350, mad(v1370, v1373, (v1366 * v1369)))) >= v1382);
    if (!v1383) return false;
    precise float v1386 = (v1316.x - v1311.y);
    precise float v1387 = (v1311.x - v1307.x);
    precise float v1388 = (v1321 - v1324.y);
    precise float v1389 = (v1324.x - v1316.y);
    precise float v1394 = rsqrt(mad(v1389, v1389, mad(v1388, v1388, mad(v1387, v1387, (v1386 * v1386)))));
    precise float v1397 = select((v1386 == 0.0f), 0.0f, (v1394 * v1386));
    precise float v1400 = select((v1387 == 0.0f), 0.0f, (v1394 * v1387));
    precise float v1403 = select((v1389 == 0.0f), 0.0f, (v1394 * v1389));
    bool v1408 = (v1382 <= mad(v1379, v1403, mad(v1394, v1388, mad(v1370, v1400, (v1366 * v1397)))));
    if (!v1408) return false;
    precise float v1411 = (v1316.x - v1311.z);
    precise float v1412 = (v1311.x - v1307.y);
    precise float v1413 = (v1321 - v1324.z);
    precise float v1414 = (v1324.x - v1316.z);
    precise float v1419 = rsqrt(mad(v1414, v1414, mad(v1413, v1413, mad(v1412, v1412, (v1411 * v1411)))));
    precise float v1422 = select((v1411 == 0.0f), 0.0f, (v1419 * v1411));
    precise float v1425 = select((v1412 == 0.0f), 0.0f, (v1419 * v1412));
    precise float v1428 = select((v1414 == 0.0f), 0.0f, (v1419 * v1414));
    bool v1433 = (v1382 <= mad(v1379, v1428, mad(v1419, v1413, mad(v1370, v1425, (v1366 * v1422)))));
    if (!v1433) return false;
    precise float v1436 = (v1316.x + v1311.z);
    precise float v1437 = (v1311.x + v1307.y);
    precise float v1438 = (v1321 + v1324.z);
    precise float v1439 = (v1324.x + v1316.z);
    precise float v1444 = rsqrt(mad(v1439, v1439, mad(v1438, v1438, mad(v1437, v1437, (v1436 * v1436)))));
    precise float v1447 = select((v1436 == 0.0f), 0.0f, (v1444 * v1436));
    precise float v1450 = select((v1437 == 0.0f), 0.0f, (v1444 * v1437));
    precise float v1455 = select((v1439 == 0.0f), 0.0f, (v1444 * v1439));
    bool v1458 = (v1382 <= mad(v1379, v1455, mad(v1444, v1438, mad(v1370, v1450, (v1366 * v1447)))));
    return v1458;
}

// Select by dword within a constant register without a local indexable array.
uint constantWord(uint slot, uint at)
{
    uint4 words = constantView(slot).data[at >> 4];
    uint2 pair = (at & 8) ? words.zw : words.xy;
    return (at & 4) ? pair.y : pair.x;
}

[numthreads(64, 1, 1)]
void main(uint3 group : SV_GroupID, uint3 tid : SV_GroupThreadID)
{
    // Decode the two view tables. Raw and constant descriptors use different addressing.
    uint4 tables = roots[1];
    uint sceneSlot = min((tables.z & 0x07ffffffu), 0x0009423eu);
    uint v7 = (sceneSlot << 2u);
    uint sceneBias = viewOffsets.Load(v7);
    uint4 dispatch = roots[2u];
    uint batch = (group.x + dispatch.x);
    uint viewBias = ((dispatch.y & 3u) << 2u);
    uint2 viewWords = viewData.Load2(viewBias); // draw records, transforms
    float4 v252 = asfloat(viewData.Load4(204 + viewBias)); // camera and its tile, of the same block
    uint record = (viewWords.x + (batch * 24u));
    uint v27 = viewKinds.Load(v7);
    bool rawScene = (v27 & 0x3fffffffu) != 0;

    // All six words of a 24-byte draw. Preserve the per-word clamp
    // (including unsigned wrap) when the raw view reaches its ceiling.
    uint4 header;
    uint bin, remapWord;
    uint sceneLimit = 0x7fffffc0u - sceneBias;
    [branch] if (rawScene) {
        ByteAddressBuffer data = ResourceDescriptorHeap[sceneSlot];
        [branch] if (record <= sceneLimit && sceneLimit - record >= 20) {
            header = data.Load4(record + sceneBias);
            uint2 tail = data.Load2(record + 16 + sceneBias);
            bin = tail.x;
            remapWord = tail.y;
        } else {
            [unroll] for (uint i = 0; i < 4; ++i)
                header[i] = data.Load(min(record + 4 * i, sceneLimit) + sceneBias);
            bin = data.Load(min(record + 16, sceneLimit) + sceneBias);
            remapWord = data.Load(min(record + 20, sceneLimit) + sceneBias);
        }
    } else {
        [unroll] for (uint i = 0; i < 4; ++i) header[i] = constantWord(sceneSlot, record + 4 * i);
        bin = constantWord(sceneSlot, record + 16);
        remapWord = constantWord(sceneSlot, record + 20);
    }
    uint draw = header.x, format = header.y, baseWord = header.z, range = header.w;

    uint objectIndex = (range & 65535u) + tid.x;
    uint meshSlot = min(draw & 0x00ffffffu, 0x0009423eu);
    uint meshBias = viewOffsets.Load(meshSlot << 2);
    bool rawMesh = (viewKinds.Load(meshSlot << 2) & 0x3fffffffu) != 0;
    bool direct = int(bin) >= 0;
    uint instanceMask, instanceStride, remapBase, remapOffset;
    if (direct) {
        instanceMask = (0xffffffffu >> (24u & ((baseWord >> 27u) ^ 0xffffffffu)));
        instanceStride = ((baseWord >> 22u) & 252u);
        remapBase = 0u;
        remapOffset = 0u;
    } else {
        uint v190 = (baseWord >> 24u);
        instanceMask = v190;
        instanceStride = 0u;
        remapBase = ((remapWord << 4u) & 0x0ffffff0u);
        remapOffset = (((remapWord >> 24u) << 8u) | v190);
    }
    uint transformIndex = (format & 0x00ffffffu);
    uint baseOffset = ((baseWord << 4u) & 0x0ffffff0u);
    bool cameraRelative = (format & 0x40000000u) != 0;
    uint transformOffset;
    if (!cameraRelative) {
        transformOffset = viewWords.y + transformIndex * 48;
    } else {
        uint instance = range >> 16;
        if (instanceStride != 0) {
            uint at = instance * instanceStride + baseOffset;
            if (rawScene) instance = rawView(sceneSlot).Load(at + sceneBias) & instanceMask;
            else instance = constantWord(sceneSlot, at) & instanceMask;
        }
        transformOffset = instance * ((format >> 22) & 252) + (transformIndex << 4);
    }

    // The transform is the same for the whole group and does not depend on the mesh.
    // Read both at once, then reject padded lanes.
    uint3 mesh;
    Transform m;
    uint tileWord;
    [branch] if (rawMesh && rawScene && transformOffset <= sceneLimit && sceneLimit - transformOffset >= 100u) {
        ByteAddressBuffer scene = ResourceDescriptorHeap[sceneSlot];
        mesh = rawView(meshSlot).Load3(meshBias);
        m.a = scene.Load4(transformOffset + sceneBias);
        m.b = scene.Load4(transformOffset + sceneBias + 16);
        m.c = scene.Load4(transformOffset + sceneBias + 32);
        tileWord = scene.Load(transformOffset + sceneBias + 100);
    } else {
        [branch] if (rawMesh) mesh = rawView(meshSlot).Load3(meshBias);
        else mesh = constantView(meshSlot).data[0].xyz;
        m = loadTransform(sceneSlot, rawScene, sceneBias, transformOffset);
        tileWord = 0;
        [branch] if (cameraRelative && int(format) < 0) {
            uint at = transformOffset + 100;
            if (rawScene) tileWord = rawView(sceneSlot).Load(min(at, sceneLimit) + sceneBias);
            else tileWord = constantWord(sceneSlot, at);
        }
    }
    if (objectIndex >= (mesh.x & 0x1ffff)) return;
    if (cameraRelative) {
        uint v520 = asuint(v252.w);
        uint v521 = uint(int(v520 << 16u) >> 16u);
        precise float v522 = asfloat(m.a.w);
        precise float v523 = (v522 - v252.x);
        precise float v524 = asfloat(m.b.w);
        precise float v525 = (v524 - v252.y);
        uint v526 = uint(int(v520) >> 16u);
        uint v583, v584;
        if (((format >> 30u) & 2u) == 0u) {
            precise float v572 = trunc((0.03125f * v524));
            precise float v573 = trunc((0.03125f * v522));
            v583 = asuint(mad(32.0f, (v573 - float(int(v521))), mad(-32.0f, v573, v523)));
            v584 = asuint(mad(32.0f, (v572 - float(int(v526))), mad(-32.0f, v572, v525)));
        } else {
            uint v564 = asuint((v523 + float(int(((uint(int(tileWord << 16u) >> 16u) - v521) << 5u)))));
            v583 = v564;
            v584 = asuint((v525 + float(int(((uint(int(tileWord) >> 16u) - v526) << 5u)))));
        }
        m.a.w = v583;
        m.b.w = v584;
        m.c.w = asuint(asfloat(m.c.w) - v252.z);
    }
    uint binIndex = (bin >> 20) & 1023;
    uint objectOffset = (objectIndex << 4u);
    uint meshLimit = (0x7fffffc0u - meshBias);
    bool earlyAppend = false;
    if (!direct) {
        uint materialIndex;
        if ((mesh.x & 0x20000000u) != 0u) {
            materialIndex = ((mesh.x >> 17u) & 4095u);
        } else {
            uint v937 = ((objectIndex << 1u) + (((((mesh.x << 4u) & 0x001ffff0u) | 12u) + (mesh.z << 1u)) + (mesh.y << 2u)));
            uint v941 = rawView(meshSlot).Load((min((0xfffffffcu & v937), meshLimit) + meshBias));
            uint v946 = select((1u == ((v937 >> 1u) & 1u)), v941, (v941 << 16u));
            materialIndex = uint(int(v946) >> 16u);
        }
        earlyAppend = int(materialIndex) < 0;
        if (!earlyAppend) {
            uint v981;
            if (remapBase == 0u) {
                v981 = materialIndex;
            } else {
                uint v957 = (remapOffset + materialIndex);
                uint v960 = (0xfffff000u & v957);
                uint v962 = (1u << (15u & v957));
                uint v966 = rawView(sceneSlot).Load(((remapBase + (1020u & (v957 >> 2u))) + sceneBias));
                uint v968 = (v966 & 65535u);
                uint v978 = select((0u != (v968 & v962)), ((((v966 >> 16u) + countbits((v968 & (0xffffffffu + v962)))) + 1u) | v960), v960);
                v981 = v978;
            }
            // Compose the local transform in the packed column order.
            uint at = baseOffset + v981 * 48;
            ByteAddressBuffer scene = ResourceDescriptorHeap[sceneSlot];
            float4 a = asfloat(scene.Load4(min(at, sceneLimit) + sceneBias));
            float4 b = asfloat(scene.Load4(min(at + 16, sceneLimit) + sceneBias));
            float4 c = asfloat(scene.Load4(min(at + 32, sceneLimit) + sceneBias));
            float3 x = asfloat(m.a.xyz), y = asfloat(m.b.xyz), z = asfloat(m.c.xyz);
            precise float3 translation = mad(c.w, z, mad(b.w, y, a.w * x)) +
                                         asfloat(uint3(m.a.w, m.b.w, m.c.w));
            precise float3 rowA = mad(c.x, z, mad(b.x, y, a.x * x));
            precise float3 rowB = mad(c.y, z, mad(b.y, y, a.y * x));
            precise float3 rowC = mad(c.z, z, mad(b.z, y, a.z * x));
            m.a = asuint(float4(rowA, translation.x));
            m.b = asuint(float4(rowB, translation.y));
            m.c = asuint(float4(rowC, translation.z));
        }
    }
    uint binStart = bin & 0x000fffffu;
    if (!earlyAppend && ((draw >> 24) & 7) != 0) {
        uint packedRadius = rawView(meshSlot).Load(min(12 + objectOffset, meshLimit) + meshBias);
        uint2 bounds = rawView(meshSlot).Load2((min(20 + objectOffset, meshLimit) + meshBias));
        View v = loadView(viewBias);
        precise float v1176, v1177, v1178, v1179;
        bool hasCone;
        if ((draw & 0x01000000u) && (bounds.y >> 14) != 0) {
            precise float v1146 = mad(0.0317460336f, float(((bounds.y >> 14u) & 63u)), -1.0f);
            precise float v1147 = mad(0.0317460336f, float(((bounds.y >> 20u) & 63u)), -1.0f);
            precise float v1152 = ((1.0f - abs(v1146)) - abs(v1147));
            uint v1155 = asuint(saturate((-v1152)));
            uint v1156 = (v1155 ^ 0x80000000u);
            uint v1157 = select((0.0f <= v1147), v1156, v1155);
            precise float v1160 = (asfloat(v1157) + v1147);
            uint v1161 = select((0.0f <= v1146), v1156, v1155);
            precise float v1164 = (asfloat(v1161) + v1146);
            precise float v1168 = max(mad(v1152, v1152, mad(v1164, v1164, (v1160 * v1160))), 1.17549435e-38f);
            precise float v1169 = rsqrt(v1168);
            v1176 = mad(0.0317460336f, float((bounds.y >> 26u)), -1.0f);
            v1177 = (v1169 * v1152);
            v1178 = (v1160 * v1169);
            v1179 = (v1164 * v1169);
            hasCone = true;
        } else {
            v1176 = 0.0f;
            v1177 = 0.0f;
            v1178 = 0.0f;
            v1179 = 0.0f;
            hasCone = false;
        }
        uint flags = (draw >> 24u);
        precise float v1184 = asfloat(m.c.x);
        precise float v1186 = asfloat(m.b.x);
        precise float v1188 = asfloat(m.a.x);
        precise float v1192 = asfloat(m.c.y);
        precise float v1194 = asfloat(m.b.y);
        precise float v1196 = asfloat(m.a.y);
        precise float v1201 = asfloat(m.c.z);
        precise float v1203 = asfloat(m.b.z);
        precise float v1205 = float((1u << (7u + (bounds.x >> 28u))));
        precise float v1206 = asfloat(m.a.z);
        precise float v1211 = (0.000488400517f * v1205);
        precise float v1215 = (-v1205);
        precise float v1216 = mad(v1211, float((4095u & bounds.x)), v1215);
        precise float v1217 = mad(v1211, float(((bounds.x >> 12u) & 4095u)), v1215);
        precise float v1218 = mad(v1211, float((4095u & bounds.y)), v1215);
        precise float v1226 = max(sqrt(mad(v1206, v1206, mad(v1196, v1196, (v1188 * v1188)))), sqrt(mad(v1203, v1203, mad(v1194, v1194, (v1186 * v1186)))));

        // Unpack the bounding sphere.
        precise float radius = (max(v1226, sqrt(mad(v1201, v1201, mad(v1192, v1192, (v1184 * v1184))))) * f16tof32((packedRadius >> 16u)));
        precise float centerX = (mad(v1218, v1184, mad(v1217, v1186, (v1216 * v1188))) + asfloat(m.a.w));
        precise float centerY = (mad(v1218, v1192, mad(v1217, v1194, (v1216 * v1196))) + asfloat(m.b.w));
        precise float centerZ = (mad(v1218, v1201, mad(v1217, v1203, (v1216 * v1206))) + asfloat(m.c.w));

        // The three flags independently enable cone, frustum and
        // hierarchical depth tests, in that order.
        if (hasCone) {
            precise float v1251 = mad(v1177, v1192, mad(v1178, v1194, (v1179 * v1196)));
            precise float v1253 = mad(v1177, v1184, mad(v1178, v1186, (v1179 * v1188)));
            precise float v1255 = mad(v1177, v1201, mad(v1178, v1203, (v1179 * v1206)));
            precise float v1258 = max(mad(v1255, v1255, mad(v1253, v1253, (v1251 * v1251))), 1.17549435e-38f);
            precise float v1259 = rsqrt(v1258);
            precise float v1260 = (v1259 * v1253);
            precise float v1261 = (v1259 * v1251);
            precise float v1262 = (v1259 * v1255);
            bool v1293;
            if ((flags & 8u) == 0u) {
                float3 v1275 = asfloat(viewData.Load3((232u + viewBias)));
                precise float v1279 = (centerX - v1275.x);
                precise float v1280 = (centerY - v1275.y);
                precise float v1281 = (centerZ - v1275.z);
                precise float v1290 = mad(v1176, (-sqrt(mad(v1281, v1281, mad(v1280, v1280, (v1279 * v1279))))), radius);
                v1293 = (mad(v1281, v1262, mad(v1279, v1260, (v1280 * v1261))) < v1290);
            } else {
                float3 v1265 = asfloat(viewData.Load3((220u + viewBias)));
                v1293 = (mad(v1265.z, v1262, mad(v1265.x, v1260, (v1265.y * v1261))) > v1176);
            }
            if (!v1293) return;
        }
        if ((flags & 2) && !insideFrustum(centerX, centerY, centerZ, radius, v)) return;
        if ((flags & 4) && !depthVisibility(centerX, centerY, centerZ, radius, v, dispatch.y)) return;
    }

    // Append exactly once to the selected bin.
    uint bias = (dispatch.y >> 28) & 12;
    uint slot;
    counters.InterlockedAdd(min(binIndex * (tables.y & 0x03ffffffu), 0x7fffffc0u - bias) + bias, 1, slot);
    float entry = asfloat((range & 0xffff0000u) | objectIndex);
    visible[min(binStart + slot, 0x07ffffffu)] = entry.xxxx;
}
