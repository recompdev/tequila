// Distant shadow traces, native form 0. The table at t252 has one dword
// per 32-byte descriptor. Both root words and the list stay constant for
// the dispatch. Retain uint wrap in the title's byte address.
ByteAddressBuffer tableList : register(t252, space1);

uint tableOffset(uint address) { return (address >> 5u) << 2u; }

uint tableOffset(uint address, uint offset)
{
    // The supplied offsets are multiples of 32.
    return ((address >> 3u) + (offset >> 3u)) & 0x1ffffffcu;
}

uint viewSlot(uint address)
{
    return min(tableList.Load(tableOffset(address)), 999999u);
}

// Issue these independent reads while looking up the tile. Only the
// descriptor numbers move ahead of the bounds checks. The actual view
// loads keep their original predicates, including for the last half wave.
// Candidate material and alpha texture indices still vary per ray.
struct ShadowViews
{
    uint camera;
    uint depth;
    uint basisCB;
    uint outputMask;
    uint frame;
    uint surface;
    uint mask;
    uint normal;
    uint settingsCB;
};

ShadowViews shadowViews(uint sceneTable, uint cameraTable)
{
    ShadowViews v;
    v.camera = viewSlot(cameraTable + 128u);
    v.depth = viewSlot(cameraTable + 224u);
    v.basisCB = tableList.Load(tableOffset(cameraTable + 384u));
    v.outputMask = viewSlot(cameraTable + 320u);
    v.frame = viewSlot(sceneTable + 320u);
    v.surface = viewSlot(sceneTable + 800u);
    v.mask = viewSlot(sceneTable + 960u);
    v.normal = viewSlot(sceneTable + 1664u);
    v.settingsCB = tableList.Load(tableOffset(sceneTable + 2240u));
    return v;
}

// Constant views with the high bit set use the shared heap and a base
// in 16-byte rows. Other entries are raw view indices with a zero base.
static const uint HEAP_VIEW_SLOT = 606783u;

float4 table_cbv(uint e, uint row)
{
    bool placed = (e >> 31u) != 0u;
    ByteAddressBuffer b = ResourceDescriptorHeap[min(placed ? HEAP_VIEW_SLOT : e, 999999u)];
    return asfloat(b.Load4((placed ? (e << 4u) : 0u) + (row << 4u)));
}

float2 table_basis(uint e, uint row)
{
    bool placed = (e >> 31u) != 0u;
    ByteAddressBuffer b = ResourceDescriptorHeap[min(placed ? HEAP_VIEW_SLOT : e, 999999u)];
    return asfloat(b.Load2((placed ? (e << 4u) : 0u) + (row << 4u)));
}

RWBuffer<float4> heap_rwbuf(uint i) { RWBuffer<float4> r = ResourceDescriptorHeap[i]; return r; }
RWTexture2D<float4> heap_rwtex2d(uint i) { RWTexture2D<float4> r = ResourceDescriptorHeap[i]; return r; }
