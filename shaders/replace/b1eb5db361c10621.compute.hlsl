// b1eb5db361c10621, compute (64 x 1 x 1). Offsets are the console program's.
//
// What it does, as its reads and writes show it. A group is one console wave of 64 lanes. It takes s7 + (v0 >> 3),
// v0 below 8: one record a group, of a buffer of 12-byte records (table 1 +0x100, buffer_load_dwordx2 idxen at
// 0x7c): word 0 a coarse cell (bits 0-13 x, 14-23 y) at which single-channel textures of table 1 (+0x20, +0x40,
// +0x60, +0xa0, +0xc0, +0xe0) are read, word 1 a tile in units of 8 pixels. Each lane is a pixel: x = (word1 << 3
// & 0x7fff8) | (v0 & 7), y = (word1 >> 16 << 3) + v1 (0x12c-0x1d8): the group is one 8 x 8 tile, lane l at column
// l % 8, row l / 8. The output, the RWTexture2D of table 1 +0x120, and the texture of table 1 +0x80 are atlases of
// such tiles: a lane's place is x = w ((c - 256) % n) + (v0 & 7) (0x678, 0x2428), y = 8 ((c - 256) / n) + v1, c
// the cell's value at +0xc0, n the dword at +0x50 and w 8, or 4 where bit 0 of the dword at +0x88 is set (table 0
// +0x1640's constants). A lane whose cell value at +0xa0 converts to 0 (0x600) stores at once (0x690): 6 bits
// round(63 sqrt(v)) and above them 2 bits min(round(k), 3), of its own value v and class k (from the cell's
// textures, or from the atlas at +0x80 where c is above 255: 6 bits value, 2 bits class). Every other lane reads
// its pixel's normal (table 0 +0x1240, 12:12 octahedral in three unorm8 channels) and depth (table 0 +0xdc0), and
// takes eight taps at offsets rotated by an angle from a 3 x 3 pattern of nibbles (0x18476352) at its pixel plus
// the dwords at +0x5fc of table 0 +0x300's constants. A tap reads the cell textures at its cell, and the atlas at
// +0x80 where that cell's c is above 255; it counts where the relative difference of its depth to the pixel's
// (with the dwords at +8 of table 1 +0's constants) is below a bound made from the normal. The lane stores the
// weighted means of value and class the same way (0x2464). The lanes whose cell value at +0xa0 is above 10 and
// whose class is 0 (0x21ec, 0x221c, 0x2240) store instead the square root of the mean of their value and the values
// of eight lanes of the wave at dx, dy = +-2 (below, "The eight reads"). The constants' names are not read; the
// arithmetic and the addresses are the console's.
//
// Made from the translation, decompiled, its bindings restored as shaders/replace/README.md states them: heap views
// through ResourceDescriptorHeap typed as the translation's handles (Texture2D<float4>, RWTexture2D<float4>,
// ByteAddressBuffer, the tile records' RWByteAddressBuffer), with its clamps (min 999999; a constant view per
// README "Descriptors"); t252 table_lists, t253 view_shifts; user data b0 space0, 8 dwords (dword 4 table 0, the
// console's s4; dword 5 table 1, s5; dword 7 Other(260)); [WaveSize(32)] and numthreads 64, the translation's. The
// names are the decompiler's SSA numbers. The translation is a register-level one: selects preserve inactive register values.
// The tap region runs only for filtered pixels, and every thread reaches the exchange barrier.
//
// The eight reads (v_readfirstlane / v_cmpx_eq / v_readlane v5 / s_andn2_wrexec loops, each under the EXEC of
// 0x2240): each gives a lane of that EXEC the v5 of lane 8 clamp(v1 + dy, 0, 7) + clamp(v0 + dx, 0, 7) (v_med3_i32
// .., 0, 7), the lane where the group's thread (v0 + dx, v1 + dy) runs:
//   0x2270-0x2288: dx, dy (-2, 0)
//   0x22b0-0x22c8: dx, dy (+2, 0)
//   0x22f8-0x2310: dx, dy (0, +2)
//   0x2338-0x2350: dx, dy (0, -2)
//   0x2368-0x2380: dx, dy (-2, -2)
//   0x2398-0x23b0: dx, dy (+2, +2)
//   0x23c8-0x23e0: dx, dy (-2, +2)
//   0x23f8-0x2410: dx, dy (+2, -2)
// added in that order to the lane's own v5 (0x2294, 0x22d4, 0x231c, 0x2358, 0x2388, 0x23b8, 0x23e8, 0x2418). A
// readlane reads the register whatever the lane's EXEC: of a lane outside the eight reads' EXEC its v5 as it
// stands, the result at 0x2208 for a lane of the taps, and for a lane that stored at once the value of 0x640-0x644
// (the two halves the ds_write at 0x688 stores). v5 is written in no lane from 0x2208 to the last read (first
// written again at 0x2418), so every read sees the same values: here each thread writes its v5 (the translation's
// value of it, the same in every case above) into xch[lane], one barrier over the group, and the threads of the
// EXEC read their eight dwords. No barrier follows the reads: xch is not written again. The loops' indices are
// below 64 by the clamps; a thread outside the EXEC reads nothing. The translation's loops (a guard of 4096 passes
// each, six barriers a pass inside a loop whose back edge is taken per thread) are taken out with them.
//
// Lanes. The console lane is the thread's SV_GroupIndex (the group is one console wave of 64; v0 = lane % 8, v1 =
// (lane / 8) % 8, the translation's numbering of the console's ids). One barrier, the one above; nothing in the
// file depends on which threads form a host wave.
//
// Wave devices taken out, each with its reason:
// - the translation's count of host waves at the start (a group-shared add and a barrier): the group is one
//   console wave, whose lane is the thread's index;
// - the first-lane read at 0x128 (s89): of v_cvt_u32 (0x4f7ffffe rcp(cvt s)) of a scalar (s_buffer_load at +0x50
//   of table 0 +0x1640's constants), at the program's start with every lane in EXEC: each thread's own value;
// - the first-lane reads of the taps (v_readfirstlane_b32 s2, v32 at 0x874, 0xbd8, 0xf3c, 0x12a0, 0x1608, 0x1974,
//   0x1cdc), each with the translation's exchange of the two host waves (four barriers): v32 is v_rcp_f32 of s2,
//   an s_cselect of 15.0 or 255.0 on bit 0 of the dword at +0x88 of the same constants, written under the EXEC the
//   read runs under; each thread's own value, which the file reads only under the tap's flag (the lane in that
//   EXEC);
// - the barriers before the console's two group-shared writes (ds_write_b32 at 0x688 and 0x2234): each lane writes
//   dword 8 v0 + v1, its own, and no instruction of the program reads group memory.
//
// Slots, bounds and dead writes:
// - each entry of a table's list (t252, at ((ud + K) >> 5) << 2) is read once, at the start (tl_<table>_<K>), with
//   no bound: the offset is below 2^29. The console loads each descriptor once into scalar registers (s_load at
//   the program's start, and table 0 +0x1240 once); the list does not change within a dispatch (larp-gpu
//   draw.rs, table_lists);
// - each shift of a slot (t253) keeps min(e, 2097151) (a root view of the layer's); the min(.., 2147483584) after
//   it goes: min(e, 2097151) << 2 is at most 8388604;
// - a handle's min(entry, 999999) stays;
// - the console's two group-shared writes (0x688, 0x2234) and their dwords go: the listing has no ds_read, no LDS
//   atomic and no other LDS access, and group memory does not outlive the group.
//
// Float forms: the translation's (v_mul_legacy_f32 as (a == 0 || b == 0) ? 0 : a * b, v_min/v_max with the select
// that orders -0 below +0, the clamp modifier as clamp, v_fma as mad; every float value precise), but two kinds,
// each equal for every operand:
// - a value times itself (x == 0 ? 0 : x * x, 16 of them) is x * x: +-0 gives +0 either way, an infinity +inf, a
//   NaN NaN;
// - max(x, x) under its select (0x43c v_max_f32 v18, -v17, -v17 clamp) is x: the select gives x for +-0, the max x
//   for any other x, a NaN included.
//
// Not established (the translation's, kept as it is):
// - every other bound of the translation's: the byte offsets' min(.., 2147483584) and wrap tests through the heap
//   views (the tile record's offset grows with the group; a constant view's e << 4), not bounded by the listing;
// - every other legacy multiply and min/max select (no operand shown finite and not NaN, or the sign of a zero
//   shown unread), precise;
// - the float mode of the adds of the eight reads: a lane that stored at once gives its neighbours a register that
//   is no float of the program's (0x640-0x644), which the host adds with its own denormal handling;
// - the 4 x F32 type of each typed view and the raw view of the tile records are the translation's.
// Departure from the console code (issue #2806): the byte of the shadow-mask atlas is that of shadow_atlas.hlsli,
// round(63 v) above a code of the class, where the console's is min(class, 3) << 6 | round(63 sqrt(v)), in every
// store and read of it here. The tiled lighting reads the byte as a plain visibility (byte / 255): the console's
// layout breaks that into blocks, and a square root is shown as light (a pixel 5% lit as 22%). The other
// replacements of the same atlas take the same byte.
#include "shadow_atlas.hlsli"

static uint _167;

ByteAddressBuffer table_lists : register(t252, space1);
ByteAddressBuffer view_shifts : register(t253, space1);
cbuffer UserData : register(b0, space0) { uint4 ud[2]; };

ByteAddressBuffer heap_ByteAddressBuffer(uint i) { ByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
RWByteAddressBuffer heap_RWByteAddressBuffer(uint i) { RWByteAddressBuffer r = ResourceDescriptorHeap[i]; return r; }
Texture2D<float4> heap_Texture2D_float4(uint i) { Texture2D<float4> r = ResourceDescriptorHeap[i]; return r; }
RWTexture2D<float4> heap_RWTexture2D_float4(uint i) { RWTexture2D<float4> r = ResourceDescriptorHeap[i]; return r; }

static uint3 gl_WorkGroupID;
static uint gl_LocalInvocationIndex;
struct SPIRV_Cross_Input
{
    uint3 gl_WorkGroupID : SV_GroupID;
    uint gl_LocalInvocationIndex : SV_GroupIndex;
};

groupshared uint xch[64];

void comp_main()
{
    uint4 _55 = ud[1u];
    // The console lane: the group is one console wave of 64 (numthreads 64), its lanes the threads in
    // order; v0 = lane % 8, v1 = (lane / 8) % 8, as the translation numbers them.
    uint _76 = gl_LocalInvocationIndex;
    uint _73 = _76 % 8u;
    uint _78 = (_76 / 8u) % 8u;
    uint _79 = _55.y;
    // Each entry of table 1's list read once (the list does not change within a dispatch: larp-gpu
    // draw.rs, table_lists): tl_<table>_<byte offset of the descriptor>.
    uint4 list_0 = table_lists.Load4((_79 >> 5u) << 2u);
    uint tl_1_0 = list_0.x;
    uint tl_1_32 = list_0.y;
    uint tl_1_64 = list_0.z;
    uint tl_1_96 = list_0.w;
    uint4 list_128 = table_lists.Load4(((_79 + 128u) >> 5u) << 2u);
    uint tl_1_128 = list_128.x;
    uint tl_1_160 = list_128.y;
    uint tl_1_192 = list_128.z;
    uint tl_1_224 = list_128.w;
    uint3 list_256 = table_lists.Load3(((_79 + 256u) >> 5u) << 2u);
    uint tl_1_256 = list_256.x;
    uint tl_1_288 = list_256.y;
    uint tl_1_320 = list_256.z;
    uint _82 = (gl_WorkGroupID.x + _55.w) * 12u;
    uint _97 = tl_1_256;
    uint _112 = ((_97 >> 31u) != 0u) ? (_97 << 4u) : view_shifts.Load(min(_97, 2097151u) << 2u);
    uint _113 = _82 + _112;
    uint _116 = min(_97, 999999u);
    uint _121 = min(((_113 < _112) ? _82 : _113), 2147483584u) >> 2u;
    float2 _130 = asfloat(heap_RWByteAddressBuffer(_116).Load2(_121 * 4u));
    uint _132 = asuint(_130.x);
    uint _134 = asuint(_130.y);
    uint _135 = _55.x;
    // Each entry of table 0's list read once (the list does not change within a dispatch: larp-gpu
    // draw.rs, table_lists): tl_<table>_<byte offset of the descriptor>.
    uint tl_0_768 = table_lists.Load(((_135 + 768u) >> 5u) << 2u);
    uint tl_0_3520 = table_lists.Load(((_135 + 3520u) >> 5u) << 2u);
    uint tl_0_4672 = table_lists.Load(((_135 + 4672u) >> 5u) << 2u);
    uint tl_0_5696 = table_lists.Load(((_135 + 5696u) >> 5u) << 2u);
    uint _145 = tl_0_5696;
    bool _147 = (_145 >> 31u) != 0u;
    uint _151 = _147 ? (_145 << 4u) : 0u;
    uint _152 = min((_147 ? 606783u : _145), 999999u);
    uint _162 = asuint(asfloat(heap_ByteAddressBuffer(_152).Load<uint>((min((_151 + 80u), 2147483584u) >> 2u) * 4 + 0)));
    uint _175 = asuint(asfloat(uint3(_167, _167, heap_ByteAddressBuffer(_152).Load<uint>(((min((_151 + 128u), 2147483584u) >> 2u) + 2u) * 4 + 0))).z);
    uint _177 = _132 & 16383u;
    uint _181 = (_132 >> 14u) & 1023u;
    uint _201 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_177, _181), 0u)).x);
    uint _235 = asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_177, _181), 0u)).x);
    float _270 = 1.0f / float(_162);
    float _272 = 4294966784.0f * _270;
    uint _278 = uint((_270 == 0.0f) ? 0.0f : _272);
    uint _279 = 7u & _73;
    uint _293 = (4u & (~(_175 << 2u))) + 4u;
    uint _294 = 4294967040u + _201;
    bool _297 = 256u > _235;
    uint64_t _299 = uint64_t(_278 + uint((uint64_t(_278) * uint64_t((-_162) * _278)) >> 32ull));
    uint _302 = uint((uint64_t(_294) * _299) >> 32ull);
    uint _306 = _294 - (_302 * _162);
    bool _307 = _162 <= _306;
    uint _309 = _307 ? (1u + _302) : _302;
    uint _313 = (_162 <= (_307 ? (_306 - _162) : _306)) ? (1u + _309) : _309;
    bool _319 = 1u == (1u & (asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_177, _181), 0u)).x) >> 2u));
    uint _323 = ((_134 << 3u) & 524280u) | _279;
    uint _326 = (((_134 >> 16u) & 65535u) << 3u) + _78;
    uint _327 = _313 << 3u;
    uint _328 = _293 * (_294 - (_313 * _162));
    bool _329 = 4294967295u != _201;
    uint _335 = _76 & 63u;
    float _363 = 1.0f / asfloat(((1u & _175) == 1u) ? 1097859072u : 1132396544u);
    uint _364 = asuint(_363);
    float _366 = asfloat(_329 ? asuint(float(_201)) : _313);
    float _367 = asfloat(_329 ? _364 : 0u);
    float _368 = _366 * _367;
    uint _418;
    uint _419;
    uint _420;
    // The atlas byte converts to finite, nonnegative FP32. Scaling +0 by
    // positive 1/63 already gives +0, here and in each filtered tap.
    if (!_329 || _201 <= 255u)
    {
        _418 = _329 ? asuint(((_366 == 0.0f) || (_367 == 0.0f)) ? 0.0f : _368) : 0u;
        _419 = _201;
        _420 = _329 ? asuint(float(_329 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_177, _181), 0u)).x) : 0u)) : 0u;
    }
    else
    {
        uint _400 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2(_328 + _279, _327 + _78), 0u)).x);
        float _405 = float((_400 >> 2u) & 255u);
        float _409 = 0.01587301678955554962158203125f * _405;
        _418 = asuint(_409);
        _419 = asuint(_409);
        _420 = asuint(float(shadow_atlas_class(_400, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2(_328 + _279, _327 + _78), _293)));
    }
    bool _421 = _297 && _319;
    uint _423 = asuint(float(_235));
    float _426 = asfloat(_421 ? _423 : _419);
    float _427 = asfloat(_421 ? _364 : _418);
    float _428 = _426 * _427;
    uint _434 = _421 ? asuint(((_426 == 0.0f) || (_427 == 0.0f)) ? 0.0f : _428) : _418;
    uint _444 = tl_0_768;
    bool _446 = (_444 >> 31u) != 0u;
    uint _449 = min((_446 ? 606783u : _444), 999999u);
    uint _459 = _446 ? (_444 << 4u) : view_shifts.Load(min(_444, 2097151u) << 2u);
    uint _460 = 1532u + _459;
    uint _470 = 1536u + _459;
    uint _482 = _421 ? asuint(float(asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_177, _181), 0u)).x))) : _420;
    float _483 = asfloat(_482);
    uint _484 = uint(_483);
    float _486 = float(asuint(asfloat(heap_ByteAddressBuffer(_449).Load<uint>((min(((_460 < _459) ? 1532u : _460), 2147483584u) >> 2u) * 4 + 0))) + _323);
    // Both coordinates convert from uint. Scaling by positive 1/3
    // stays finite and nonnegative, including +0.
    float _487 = 0.3333333432674407958984375f * _486;
    float _491 = frac(_487);
    float _493 = (_491 >= 1.0f) ? 0.999999940395355224609375f : _491;
    float _501 = 3.0f * _493;
    float _505 = float(asuint(asfloat(heap_ByteAddressBuffer(_449).Load<uint>((min(((_470 < _459) ? 1536u : _470), 2147483584u) >> 2u) * 4 + 0))) + _326);
    float _506 = 0.3333333432674407958984375f * _505;
    float _509 = frac(_506);
    float _511 = (_509 >= 1.0f) ? 0.999999940395355224609375f : _509;
    uint _518 = uint(int(mad(9.0f, _511, (_493 == 0.0f) ? 0.0f : _501)));
    bool _519 = 0u != _518;
    uint shift = ((_518 << 2u) + 28u) & 28u;
    float _537 = _519 ? float((407331666u >> shift) & 15u) : asfloat(1063675494u);
    float _538 = 0.100000001490116119384765625f * _537;
    float _544 = float(int(asuint(heap_Texture2D_float4(min(tl_1_160, 999999u)).Load(int3(uint2(_177, _181), 0u)).x)));
    float _548 = mad(asfloat(_519 ? asuint((_537 == 0.0f) ? 0.0f : _538) : 1063675494u), 1.111111164093017578125f, 0.0555555559694766998291015625f);
    float4 _564 = heap_Texture2D_float4(min(tl_0_4672, 999999u)).Load(int3(uint2(_323, _326), 0u));
    float _566 = _564.y;
    float _567 = _564.z;
    float _568 = _564.w;
    uint _578 = tl_1_320;
    bool _580 = (_578 >> 31u) != 0u;
    uint _583 = _580 ? (_578 << 4u) : 0u;
    uint _584 = min((_580 ? 606783u : _578), 999999u);
    uint _588 = min((_583 + 128u), 2147483584u) >> 2u;
    float3 _598 = asfloat(heap_ByteAddressBuffer(_584).Load3(_588 * 4u));
    float _600 = _598.y;
    uint _605 = min((_583 + 144u), 2147483584u) >> 2u;
    float3 _615 = asfloat(heap_ByteAddressBuffer(_584).Load3(_605 * 4u));
    float _617 = _615.y;
    float _619 = 255.0f * _566;
    float _623 = 255.0f * _567;
    float _626 = 255.0f * _568;
    uint _633 = (uint((_567 == 0.0f) ? 0.0f : _623) << 8u) | uint((_566 == 0.0f) ? 0.0f : _619);
    float _642 = mad(0.0004884005174972116947174072265625f, float(4095u & _633), -1.0f);
    float _645 = mad(0.0004884005174972116947174072265625f, float((((uint((_568 == 0.0f) ? 0.0f : _626) << 16u) | _633) >> 12u) & 4095u), -1.0f);
    float _647 = 1.0f - abs(_642);
    float _650 = _647 - abs(_645);
    float _651 = (-0.0f) - _650;
    float _658 = clamp(_651, 0.0f, 1.0f);
    float _659 = (-0.0f) - _658;
    float _662 = ((0.0f <= _645) ? _659 : _658) + _645;
    bool _664 = 0u == _484;
    float _665 = _662 * _662;
    bool _666 = _662 == 0.0f;
    float _668 = ((0.0f <= _642) ? _659 : _658) + _642;
    float _669 = 0.636619746685028076171875f * _544;
    float _672 = (_544 == 0.0f) ? 0.0f : _669;
    float _675 = rsqrt(mad(_650, _650, mad(_668, _668, _665)));
    float _676 = _662 * _675;
    bool _677 = _675 == 0.0f;
    float _679 = (_666 || _677) ? 0.0f : _676;
    float _680 = _668 * _675;
    float _683 = ((_668 == 0.0f) || _677) ? 0.0f : _680;
    float _684 = _675 * _650;
    float _687 = (_677 || (_650 == 0.0f)) ? 0.0f : _684;
    float _688 = _600 * _679;
    bool _690 = _679 == 0.0f;
    float _693 = _617 * _679;
    float _701 = abs(mad(_598.z, _687, mad(_598.x, _683, ((_600 == 0.0f) || _690) ? 0.0f : _688)));
    float _702 = 1.0f - _701;
    float _703 = abs(mad(_615.z, _687, mad(_615.x, _683, ((_617 == 0.0f) || _690) ? 0.0f : _693)));
    float _704 = 1.0f - _703;
    float _705 = _701 * _701;
    bool _706 = _701 == 0.0f;
    float _707 = _705;
    float _711 = _703 * _703;
    bool _712 = _703 == 0.0f;
    float _713 = _711;
    float _715 = sqrt(_702);
    float _716 = 0.0187292993068695068359375f * _701;
    float _721 = 0.0187292993068695068359375f * _703;
    float _724 = sqrt(_704);
    float _725 = (-0.0f) - (_706 ? 0.0f : _716);
    float _726 = mad(_725, _707, mad(0.074261002242565155029296875f, _707, mad(-0.212114393711090087890625f, _701, 1.570728778839111328125f)));
    float _727 = (-0.0f) - (_712 ? 0.0f : _721);
    float _728 = mad(_727, _713, mad(0.074261002242565155029296875f, _713, mad(-0.212114393711090087890625f, _703, 1.570728778839111328125f)));
    float _729 = _672 * _715;
    bool _730 = _672 == 0.0f;
    float _733 = (_730 || (_715 == 0.0f)) ? 0.0f : _729;
    float _734 = 0.15915493667125701904296875f * _548;
    float _738 = _672 * _724;
    float _741 = (_730 || (_724 == 0.0f)) ? 0.0f : _738;
    float _742 = _733 * _726;
    float _747 = (-0.0f) - _733;
    float _750 = _741 * _728;
    float _755 = (-0.0f) - _741;
    float _757 = mad(0.25f, mad(_726, _747, _544), ((_733 == 0.0f) || (_726 == 0.0f)) ? 0.0f : _742);
    uint _759 = asuint(_757);
    float _760 = (-0.0f) - trunc((_548 == 0.0f) ? 0.0f : _734);
    float _761 = mad(_548, 0.15915493667125701904296875f, _760);
    float _762 = mad(0.25f, mad(_728, _755, _544), ((_741 == 0.0f) || (_728 == 0.0f)) ? 0.0f : _750);
    uint _763 = asuint(_762);
    float _765 = _761 - round(_761);
    float _767 = (_761 == 0.0f) ? _761 : _765;
    float _768 = _767 * 6.283185482025146484375f;
    float _771 = abs(_767);
    float _773 = (_771 == 0.25f) ? 0.0f : cos(_768);
    uint _774 = asuint(_773);
    float _781 = (((_759 | _763) & 2147483647u) == 0u) ? asfloat(_759 & _763) : max(_757, _762);
    float _786 = (_771 == 0.5f) ? 0.0f : sin(_768);
    uint _787 = asuint(_786);
    float _788 = float(_484);
    uint _789 = asuint(_788);
    bool _790 = 3.0f < _781;
    bool _792 = _664 ? false : (!_790);
    float _794 = _757 * _757;
    bool _795 = _757 == 0.0f;
    uint _797 = asuint(_794);
    float _799 = _762 * _762;
    bool _800 = _762 == 0.0f;
    uint _802 = asuint(_799);
    float _805 = asfloat(_792 ? _797 : _484);
    float _806 = (-1.082021236419677734375f) * _805;
    float _812 = asfloat(_792 ? _802 : 1065353216u);
    float _813 = (-1.082021236419677734375f) * _812;
    float _827 = 1.0f - asfloat(_792 ? asuint(exp2(asfloat(_792 ? asuint((_805 == 0.0f) ? 0.0f : _806) : _484))) : _484);
    uint _829 = _792 ? asuint(_827) : _484;
    float _831 = 1.0f - asfloat(_792 ? asuint(exp2(asfloat(_792 ? asuint((_812 == 0.0f) ? 0.0f : _813) : 1065353216u))) : 1065353216u);
    uint _833 = _792 ? asuint(_831) : 1065353216u;
    float _848 = asfloat(_792 ? asuint(((_833 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_833))) : 1065353216u);
    float _849 = asfloat(_792 ? asuint(((_829 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_829))) : _484);
    float _850 = _848 * _849;
    uint _856 = _792 ? asuint(((_848 == 0.0f) || (_849 == 0.0f)) ? 0.0f : _850) : 1065353216u;
    float4 _870 = heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2(_323, _326), 0u));
    float _872 = _870.x;
    uint _873 = asuint(_872);
    uint _881 = tl_1_0;
    bool _883 = (_881 >> 31u) != 0u;
    uint _886 = min((_883 ? 606783u : _881), 999999u);
    uint _896 = _883 ? (_881 << 4u) : view_shifts.Load(min(_881, 2097151u) << 2u);
    uint _897 = 8u + _896;
    uint _905 = 12u + _896;
    uint _913 = uint(_544);
    float _914 = asfloat(heap_ByteAddressBuffer(_886).Load<uint>((min(((_905 < _896) ? 12u : _905), 2147483584u) >> 2u) * 4 + 0)) + 1.0f;
    float _915 = _914 - _872;
    float _916 = 1.0f / _915;
    float _917 = abs(asfloat(heap_ByteAddressBuffer(_886).Load<uint>((min(((_897 < _896) ? 8u : _897), 2147483584u) >> 2u) * 4 + 0)));
    float _918 = abs(_916);
    float _919 = _917 * _918;
    bool _920 = _917 == 0.0f;
    float _923 = (_920 || (_918 == 0.0f)) ? 0.0f : _919;
    uint _924 = asuint(_923);
    bool _925 = 0u == _913;
    // The direct-store override repeats the _421 operands already in _434.
    // Direct lanes still publish both packed halves to the group exchange.
    uint _4852;
    uint classBits = 0u;
    if (_925)
    {
        uint _951 = _434 & 2147483647u;
        uint _952 = _951 - 939524096u;
        uint _959 = ((_952 + 4095u) + ((_952 >> 13u) & 1u)) >> 13u;
        uint _966 = _951 >> 23u;
        uint _968 = 126u - _966;
        uint _971 = (_968 > 31u) ? 31u : _968;
        uint _977 = (_966 == 0u) ? 0u : ((_951 & 8388607u) | 8388608u);
        uint _978 = _977 >> _971;
        uint _979 = _971 - 1u;
        uint _1008 = _924 & 2147483647u;
        uint _1009 = _1008 - 939524096u;
        uint _1014 = ((_1009 + 4095u) + ((_1009 >> 13u) & 1u)) >> 13u;
        uint _1019 = _1008 >> 23u;
        uint _1020 = 126u - _1019;
        uint _1022 = (_1020 > 31u) ? 31u : _1020;
        uint _1026 = (_1019 == 0u) ? 0u : ((_1008 & 8388607u) | 8388608u);
        uint _1027 = _1026 >> _1022;
        uint _1028 = _1022 - 1u;
        uint _1050 = ((((_1008 > 2139095040u) ? (((_1008 >> 13u) & 1023u) | 32256u) : ((_1008 < 947912704u) ? (_1027 + (((_1026 >> _1028) & 1u) & (uint((_1026 & ((1u << _1028) - 1u)) != 0u) | (_1027 & 1u)))) : ((_1008 == 2139095040u) ? 31744u : ((_1014 >= 31744u) ? 31744u : _1014)))) | ((_924 >> 16u) & 32768u)) & 65535u) << 16u;
        uint lowHalf = ((((_951 > 2139095040u) ? (((_951 >> 13u) & 1023u) | 32256u) : ((_951 < 947912704u) ? (_978 + (((_977 >> _979) & 1u) & (uint((_977 & ((1u << _979) - 1u)) != 0u) | (_978 & 1u)))) : ((_951 == 2139095040u) ? 31744u : ((_959 >= 31744u) ? 31744u : _959)))) | ((_434 >> 16u) & 32768u)) & 65535u);
        _4852 = lowHalf | _1050;
        uint direct = shadow_atlas_pack(uint(mad(63.0f, asfloat(_434), 0.5f)), min(3u, uint(0.5f + _483)), uint2(_328 + _279, _327 + _78), _293);
        heap_RWTexture2D_float4(min(tl_1_288, 999999u))[uint2(_328 + _279, _327 + _78)] = asfloat(direct).xxxx;
    }
    else
    {
        // Only filtered pixels execute these eight taps. No wave operations occur here.
        float _1103 = asfloat(_856);
        float _1104 = asfloat(_434);
        float _1105 = _1103 * _1104;
        bool _1106 = _1103 == 0.0f;
        uint _1111 = asuint((_1106 || (_1104 == 0.0f)) ? 0.0f : _1105);
        float _1112 = asfloat(_482);
        float _1113 = _1103 * _1112;
        uint _1118 = asuint((_1106 || (_1112 == 0.0f)) ? 0.0f : _1113);
        float _1119 = 0.000624999986030161380767822265625f * _781;
        bool _1126 = _664 || _790;
        float _1127 = 0.313111007213592529296875f * _773;
        bool _1129 = _773 == 0.0f;
        float _1133 = 0.10134445130825042724609375f * _773;
        float _1143 = (-0.0f) - asfloat(_1126 ? asuint(_1129 ? 0.0f : _1133) : 0u);
        float _1147 = asfloat(_1126 ? asuint(mad(0.10134445130825042724609375f, _786, asfloat(_1126 ? asuint(_1129 ? 0.0f : _1127) : _873))) : _873);
        float _1148 = _757 * _1147;
        float _1154 = asfloat(_1126 ? asuint(mad(0.313111007213592529296875f, _786, _1143)) : 0u);
        float _1155 = _762 * _1154;
        uint _1161 = _1126 ? 1061509495u : _873;
        uint _1168 = _1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_1154 == 0.0f)) ? 0.0f : _1155) : 0u))) : 0u;
        uint _1169 = _1126 ? 1051230278u : 0u;
        bool _1172 = !_1126;
        uint _1175 = _1172 ? 4294967294u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_1147 == 0.0f)) ? 0.0f : _1148) : 0u))) : 0u);
        float _1177 = asfloat(_1172 ? _797 : _1161);
        float _1178 = (-1.082021236419677734375f) * _1177;
        float _1183 = asfloat(_1172 ? _802 : _1169);
        float _1184 = (-1.082021236419677734375f) * _1183;
        float _1198 = 0.0497870743274688720703125f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_1177 == 0.0f) ? 0.0f : _1178) : _1161))) : _1161);
        uint _1201 = _1172 ? asuint(_1198) : _1161;
        float _1203 = 1.0f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_1183 == 0.0f) ? 0.0f : _1184) : _1169))) : _1169);
        uint _1205 = _1172 ? asuint(_1203) : _1169;
        uint _1220 = _1172 ? 1065353216u : _1169;
        float _1221 = asfloat(_1172 ? asuint(((_1205 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_1205))) : _1168);
        float _1222 = asfloat(_1172 ? asuint(((_1201 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_1201))) : _1161);
        float _1223 = _1221 * _1222;
        uint _1229 = _1172 ? asuint(((_1221 == 0.0f) || (_1222 == 0.0f)) ? 0.0f : _1223) : _1161;
        uint _1230 = _1172 ? 0u : _1168;
        uint _1232 = (_1175 + _279);
        uint _1234 = (_1230 + _78);
        // Each active tap splits signed coordinates by floor division by 8.
        // For x < -1 the original divides (x + 8) then subtracts 1;
        // x == -1 gives (-1, 7) too.
        uint _1272 = uint(int(_1232) >> 3);
        uint _1274 = (_1232 & 7u);
        uint _1310 = uint(int(_1234) >> 3);
        uint _1312 = (_1234 & 7u);
        uint _1314 = (_1272 + _177);
        uint _1316 = (_1310 + _181);
        uint _1317 = 0u;
        uint _1318 = _434;
        uint _1331 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_1314, _1316), 0u)).x);
        bool _1332 = 4294967295u != _1331;
        uint _1347 = _1332 ? _364 : _1318;
        float _1381 = asfloat(_1347);
        float _1382 = asfloat(_1332 ? asuint(float(_1331)) : _1318);
        float _1383 = _1381 * _1382;
        bool _1393 = 255u < _1331;
        uint _1454;
        uint _1456;
        uint _1457;
        if (!_1332 || !_1393)
        {
            _1454 = _1274;
            _1456 = _1332 ? asuint(float(_1332 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_1314, _1316), 0u)).x) : _1317)) : _1317;
            _1457 = _1332 ? asuint(((_1381 == 0.0f) || (_1382 == 0.0f)) ? 0.0f : _1383) : _1318;
        }
        else
        {
            uint _1397 = 4294967040u + _1331;
            uint _1401 = uint((uint64_t(_1397) * _299) >> 32ull);
            uint _1404 = _1397 - (_1401 * _162);
            bool _1407 = _1332 && (_1393 && (_162 <= _1404));
            uint _1408 = _1407 ? (1u + _1401) : _1401;
            uint _1415 = (_1332 && (_1393 && (_162 <= (_1407 ? (_1404 - _162) : _1404)))) ? (1u + _1408) : _1408;
            uint _1416 = _1415 * _162;
            uint _1437 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_1397 - _1416)) + _1274, (_1415 << 3u) + _1312), 0u)).x);
            uint _1440 = shadow_atlas_class(_1437, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_1397 - _1416)) + _1274, (_1415 << 3u) + _1312), _293);
            float _1442 = float((_1437 >> 2u) & 255u);
            float _1446 = 0.01587301678955554962158203125f * _1442;
            _1454 = _1440;
            _1456 = asuint(float(_1440 & 255u));
            _1457 = asuint(_1446);
        }
        uint _1462 = (_1230 + _326);
        float _1463 = asfloat(_1220);
        float _1464 = asfloat(asuint((_781 == 0.0f) ? 0.0f : _1119));
        float _1465 = _1463 * _1464;
        bool _1467 = _1464 == 0.0f;
        uint _1471 = asuint(((_1463 == 0.0f) || _1467) ? 0.0f : _1465);
        float _1486 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2((_1175 + _323), _1462), 0u)).x));
        float _1490 = 1.0f / _1486;
        float _1494 = abs(_1490);
        float _1495 = _917 * _1494;
        float _1502 = 1.0f / asfloat(asuint((_920 || (_1494 == 0.0f)) ? 0.0f : _1495));
        float _1505 = (-0.0f) - _923;
        uint _1509 = asuint(mad(_1505, _1502, 1.0f));
        bool _1513 = abs(asfloat(_1509)) < asfloat(_1471);
        uint _1540 = _1513 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_1314, _1316), 0u)).x) : _1509;
        uint _1553 = _1513 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_1314, _1316), 0u)).x) : _1462;
        bool _1554 = (1u < _484) || _792;
        uint _1556 = _1513 ? (_1554 ? _1229 : 1065353216u) : _1229;
        float _1557 = asfloat(_1556);
        float _1558 = _1557 + _1103;
        uint _1560 = _1513 ? asuint(_1558) : _856;
        uint _1565 = _1513 ? asuint(float(_1540)) : _1454;
        float _1573 = asfloat(_1565);
        float _1574 = 0.0039215688593685626983642578125f * _1573;
        bool _1582 = (_1513 && ((256u > _1540) && (1u == (_1513 ? (1u & (_1513 ? ((_1513 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_1314, _1316), 0u)).x) : _1471) >> 2u) : _1471)) : _1471))));
        uint _1584 = _1513 ? (_1582 ? (_1513 ? asuint(float(_1553)) : _1509) : _1456) : _1509;
        uint _1586 = _1513 ? (_1582 ? (_1513 ? asuint((_1573 == 0.0f) ? 0.0f : _1574) : _1471) : _1457) : _1471;
        float _1587 = asfloat(_1584);
        uint _1591 = _1513 ? asuint(mad(_1587, _1557, asfloat(_1118))) : _1118;
        uint _1596 = _1513 ? asuint(mad(asfloat(_1586), _1557, asfloat(_1111))) : _1111;
        uint _1598 = _1584 | _789;
        uint _1604 = _1513 ? asuint(((_1598 & 2147483647u) == 0u) ? asfloat(_1598) : min(_1587, _788)) : _789;
        float _1605 = 0.049870558083057403564453125f * _786;
        bool _1607 = _786 == 0.0f;
        float _1611 = (-0.60394322872161865234375f) * _786;
        float _1617 = (-0.0f) - asfloat(_1126 ? asuint(_1607 ? 0.0f : _1605) : _1556);
        float _1625 = asfloat(_1126 ? asuint(mad(-0.60394322872161865234375f, _773, _1617)) : _1556);
        float _1626 = _757 * _1625;
        float _1632 = asfloat(_1126 ? asuint(mad(0.049870558083057403564453125f, _773, asfloat(_1126 ? asuint(_1607 ? 0.0f : _1611) : _1586))) : _1586);
        float _1633 = _762 * _1632;
        uint _1639 = _1126 ? 1056763324u : _1556;
        uint _1646 = _1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_1632 == 0.0f)) ? 0.0f : _1633) : _1586))) : _1553;
        uint _1647 = _1126 ? 1058742972u : _1586;
        uint _1651 = _1172 ? 2u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_1625 == 0.0f)) ? 0.0f : _1626) : _1584))) : _1584);
        float _1652 = asfloat(_1172 ? _797 : _1639);
        float _1653 = (-1.082021236419677734375f) * _1652;
        float _1658 = asfloat(_1172 ? _802 : _1647);
        float _1659 = (-1.082021236419677734375f) * _1658;
        float _1673 = 0.0497870743274688720703125f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_1652 == 0.0f) ? 0.0f : _1653) : _1639))) : _1639);
        uint _1675 = _1172 ? asuint(_1673) : _1639;
        float _1677 = 1.0f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_1658 == 0.0f) ? 0.0f : _1659) : _1647))) : _1647);
        uint _1679 = _1172 ? asuint(_1677) : _1647;
        uint _1694 = _1172 ? 1065353216u : _1647;
        float _1695 = asfloat(_1172 ? asuint(((_1679 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_1679))) : _1646);
        float _1696 = asfloat(_1172 ? asuint(((_1675 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_1675))) : _1639);
        float _1697 = _1695 * _1696;
        uint _1703 = _1172 ? asuint(((_1695 == 0.0f) || (_1696 == 0.0f)) ? 0.0f : _1697) : _1639;
        uint _1704 = _1172 ? 0u : _1646;
        uint _1706 = (_1651 + _279);
        uint _1708 = (_1704 + _78);
        uint _1744 = uint(int(_1706) >> 3);
        uint _1746 = (_1706 & 7u);
        uint _1782 = uint(int(_1708) >> 3);
        uint _1784 = (_1708 & 7u);
        uint _1786 = (_1744 + _177);
        uint _1788 = (_1782 + _181);
        uint _1789 = 0u;
        uint _1790 = _434;
        uint _1803 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_1786, _1788), 0u)).x);
        bool _1804 = 4294967295u != _1803;
        uint _1819 = _1804 ? _364 : _1790;
        float _1847 = asfloat(_1819);
        float _1848 = asfloat(_1804 ? asuint(float(_1803)) : _1790);
        float _1849 = _1847 * _1848;
        bool _1859 = 255u < _1803;
        uint _1920;
        uint _1922;
        uint _1923;
        if (!_1804 || !_1859)
        {
            _1920 = _1746;
            _1922 = _1804 ? asuint(float(_1804 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_1786, _1788), 0u)).x) : _1789)) : _1789;
            _1923 = _1804 ? asuint(((_1847 == 0.0f) || (_1848 == 0.0f)) ? 0.0f : _1849) : _1790;
        }
        else
        {
            uint _1863 = 4294967040u + _1803;
            uint _1867 = uint((uint64_t(_1863) * _299) >> 32ull);
            uint _1870 = _1863 - (_1867 * _162);
            bool _1873 = _1804 && (_1859 && (_162 <= _1870));
            uint _1874 = _1873 ? (1u + _1867) : _1867;
            uint _1881 = (_1804 && (_1859 && (_162 <= (_1873 ? (_1870 - _162) : _1870)))) ? (1u + _1874) : _1874;
            uint _1882 = _1881 * _162;
            uint _1903 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_1863 - _1882)) + _1746, (_1881 << 3u) + _1784), 0u)).x);
            uint _1906 = shadow_atlas_class(_1903, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_1863 - _1882)) + _1746, (_1881 << 3u) + _1784), _293);
            float _1908 = float((_1903 >> 2u) & 255u);
            float _1912 = 0.01587301678955554962158203125f * _1908;
            _1920 = _1906;
            _1922 = asuint(float(_1906 & 255u));
            _1923 = asuint(_1912);
        }
        uint _1928 = (_1704 + _326);
        float _1929 = asfloat(_1694);
        float _1930 = _1929 * _1464;
        uint _1935 = asuint(((_1929 == 0.0f) || _1467) ? 0.0f : _1930);
        float _1950 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2((_1651 + _323), _1928), 0u)).x));
        float _1954 = 1.0f / _1950;
        float _1958 = abs(_1954);
        float _1959 = _917 * _1958;
        float _1966 = 1.0f / asfloat(asuint((_920 || (_1958 == 0.0f)) ? 0.0f : _1959));
        uint _1972 = asuint(mad(_1505, _1966, 1.0f));
        bool _1976 = abs(asfloat(_1972)) < asfloat(_1935);
        uint _2003 = _1976 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_1786, _1788), 0u)).x) : _1972;
        uint _2016 = _1976 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_1786, _1788), 0u)).x) : _1928;
        uint _2018 = _1976 ? (_1554 ? _1703 : 1065353216u) : _1703;
        float _2019 = asfloat(_2018);
        float _2021 = _2019 + asfloat(_1560);
        uint _2023 = _1976 ? asuint(_2021) : _1560;
        uint _2028 = _1976 ? asuint(float(_2003)) : _1920;
        float _2036 = asfloat(_2028);
        float _2037 = 0.0039215688593685626983642578125f * _2036;
        bool _2044 = (_1976 && ((256u > _2003) && (1u == (_1976 ? (1u & (_1976 ? ((_1976 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_1786, _1788), 0u)).x) : _1935) >> 2u) : _1935)) : _1935))));
        uint _2046 = _1976 ? (_2044 ? (_1976 ? asuint(float(_2016)) : _1972) : _1922) : _1972;
        uint _2048 = _1976 ? (_2044 ? (_1976 ? asuint((_2036 == 0.0f) ? 0.0f : _2037) : _1935) : _1923) : _1935;
        float _2049 = asfloat(_2046);
        uint _2053 = _1976 ? asuint(mad(_2049, _2019, asfloat(_1591))) : _1591;
        uint _2058 = _1976 ? asuint(mad(asfloat(_2048), _2019, asfloat(_1596))) : _1596;
        uint _2061 = _2046 | _1604;
        uint _2067 = _1976 ? asuint(((_2061 & 2147483647u) == 0u) ? asfloat(_2061) : min(_2049, asfloat(_1604))) : _1604;
        float _2068 = 0.52641427516937255859375f * _786;
        float _2073 = 0.52641427516937255859375f * _773;
        float _2078 = (-0.0f) - asfloat(_1126 ? asuint(_1607 ? 0.0f : _2068) : _2018);
        float _2087 = asfloat(_1126 ? asuint(mad(0.8396389484405517578125f, _773, _2078)) : _2018);
        float _2088 = _757 * _2087;
        float _2094 = asfloat(_1126 ? asuint(mad(0.8396389484405517578125f, _786, asfloat(_1126 ? asuint(_1129 ? 0.0f : _2073) : _2048))) : _2048);
        float _2095 = _762 * _2094;
        uint _2101 = _1126 ? 1038038256u : _2018;
        uint _2108 = _1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_2094 == 0.0f)) ? 0.0f : _2095) : _2048))) : _2016;
        uint _2109 = _1126 ? 1065202428u : _2048;
        uint _2113 = _1172 ? 0u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_2087 == 0.0f)) ? 0.0f : _2088) : _2046))) : _2046);
        float _2114 = asfloat(_1172 ? _797 : _2101);
        float _2115 = (-1.082021236419677734375f) * _2114;
        float _2120 = asfloat(_1172 ? _802 : _2109);
        float _2121 = (-1.082021236419677734375f) * _2120;
        float _2135 = 1.0f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_2114 == 0.0f) ? 0.0f : _2115) : _2101))) : _2101);
        uint _2137 = _1172 ? asuint(_2135) : _2101;
        float _2139 = 0.0497870743274688720703125f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_2120 == 0.0f) ? 0.0f : _2121) : _2109))) : _2109);
        uint _2141 = _1172 ? asuint(_2139) : _2109;
        uint _2156 = _1172 ? 1065353216u : _2109;
        float _2157 = asfloat(_1172 ? asuint(((_2141 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_2141))) : _2108);
        float _2158 = asfloat(_1172 ? asuint(((_2137 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_2137))) : _2101);
        float _2159 = _2157 * _2158;
        uint _2165 = _1172 ? asuint(((_2157 == 0.0f) || (_2158 == 0.0f)) ? 0.0f : _2159) : _2101;
        uint _2166 = _1172 ? 4294967294u : _2108;
        uint _2168 = (_2113 + _279);
        uint _2170 = (_2166 + _78);
        uint _2206 = uint(int(_2168) >> 3);
        uint _2208 = (_2168 & 7u);
        uint _2244 = uint(int(_2170) >> 3);
        uint _2246 = (_2170 & 7u);
        uint _2248 = (_2206 + _177);
        uint _2250 = (_2244 + _181);
        uint _2251 = 0u;
        uint _2252 = _434;
        uint _2265 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_2248, _2250), 0u)).x);
        bool _2266 = 4294967295u != _2265;
        uint _2281 = _2266 ? _364 : _2252;
        float _2309 = asfloat(_2281);
        float _2310 = asfloat(_2266 ? asuint(float(_2265)) : _2252);
        float _2311 = _2309 * _2310;
        bool _2321 = 255u < _2265;
        uint _2382;
        uint _2384;
        uint _2385;
        if (!_2266 || !_2321)
        {
            _2382 = _2208;
            _2384 = _2266 ? asuint(float(_2266 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_2248, _2250), 0u)).x) : _2251)) : _2251;
            _2385 = _2266 ? asuint(((_2309 == 0.0f) || (_2310 == 0.0f)) ? 0.0f : _2311) : _2252;
        }
        else
        {
            uint _2325 = 4294967040u + _2265;
            uint _2329 = uint((uint64_t(_2325) * _299) >> 32ull);
            uint _2332 = _2325 - (_2329 * _162);
            bool _2335 = _2266 && (_2321 && (_162 <= _2332));
            uint _2336 = _2335 ? (1u + _2329) : _2329;
            uint _2343 = (_2266 && (_2321 && (_162 <= (_2335 ? (_2332 - _162) : _2332)))) ? (1u + _2336) : _2336;
            uint _2344 = _2343 * _162;
            uint _2365 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_2325 - _2344)) + _2208, (_2343 << 3u) + _2246), 0u)).x);
            uint _2368 = shadow_atlas_class(_2365, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_2325 - _2344)) + _2208, (_2343 << 3u) + _2246), _293);
            float _2370 = float((_2365 >> 2u) & 255u);
            float _2374 = 0.01587301678955554962158203125f * _2370;
            _2382 = _2368;
            _2384 = asuint(float(_2368 & 255u));
            _2385 = asuint(_2374);
        }
        uint _2390 = (_2166 + _326);
        float _2391 = asfloat(_2156);
        float _2392 = _2391 * _1464;
        uint _2397 = asuint(((_2391 == 0.0f) || _1467) ? 0.0f : _2392);
        float _2412 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2((_2113 + _323), _2390), 0u)).x));
        float _2416 = 1.0f / _2412;
        float _2420 = abs(_2416);
        float _2421 = _917 * _2420;
        float _2428 = 1.0f / asfloat(asuint((_920 || (_2420 == 0.0f)) ? 0.0f : _2421));
        uint _2434 = asuint(mad(_1505, _2428, 1.0f));
        bool _2438 = abs(asfloat(_2434)) < asfloat(_2397);
        uint _2465 = _2438 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_2248, _2250), 0u)).x) : _2434;
        uint _2478 = _2438 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_2248, _2250), 0u)).x) : _2390;
        uint _2480 = _2438 ? (_1554 ? _2165 : 1065353216u) : _2165;
        float _2481 = asfloat(_2480);
        float _2483 = _2481 + asfloat(_2023);
        uint _2485 = _2438 ? asuint(_2483) : _2023;
        uint _2490 = _2438 ? asuint(float(_2465)) : _2382;
        float _2498 = asfloat(_2490);
        float _2499 = 0.0039215688593685626983642578125f * _2498;
        bool _2506 = (_2438 && ((256u > _2465) && (1u == (_2438 ? (1u & (_2438 ? ((_2438 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_2248, _2250), 0u)).x) : _2397) >> 2u) : _2397)) : _2397))));
        uint _2508 = _2438 ? (_2506 ? (_2438 ? asuint(float(_2478)) : _2434) : _2384) : _2434;
        uint _2510 = _2438 ? (_2506 ? (_2438 ? asuint((_2498 == 0.0f) ? 0.0f : _2499) : _2397) : _2385) : _2397;
        float _2511 = asfloat(_2508);
        uint _2515 = _2438 ? asuint(mad(_2511, _2481, asfloat(_2053))) : _2053;
        uint _2520 = _2438 ? asuint(mad(asfloat(_2510), _2481, asfloat(_2058))) : _2058;
        uint _2523 = _2508 | _2067;
        uint _2529 = _2438 ? asuint(((_2523 & 2147483647u) == 0u) ? asfloat(_2523) : min(_2511, asfloat(_2067))) : _2067;
        float _2530 = 0.4471255838871002197265625f * _773;
        float _2535 = 0.875667273998260498046875f * _773;
        float _2545 = (-0.0f) - asfloat(_1126 ? asuint(_1129 ? 0.0f : _2535) : _2510);
        float _2549 = asfloat(_1126 ? asuint(mad(0.875667273998260498046875f, _786, asfloat(_1126 ? asuint(_1129 ? 0.0f : _2530) : _2480))) : _2480);
        float _2550 = _757 * _2549;
        float _2556 = asfloat(_1126 ? asuint(mad(0.4471255838871002197265625f, _786, _2545)) : _2510);
        float _2557 = _762 * _2556;
        uint _2563 = _1126 ? 1039084608u : _2480;
        uint _2570 = _1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_2556 == 0.0f)) ? 0.0f : _2557) : _2510))) : _2478;
        uint _2571 = _1126 ? 1065071634u : _2510;
        uint _2575 = _1172 ? 0u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_2549 == 0.0f)) ? 0.0f : _2550) : _2508))) : _2508);
        float _2576 = asfloat(_1172 ? _797 : _2563);
        float _2577 = (-1.082021236419677734375f) * _2576;
        float _2582 = asfloat(_1172 ? _802 : _2571);
        float _2583 = (-1.082021236419677734375f) * _2582;
        float _2597 = 1.0f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_2576 == 0.0f) ? 0.0f : _2577) : _2563))) : _2563);
        uint _2599 = _1172 ? asuint(_2597) : _2563;
        float _2601 = 0.0497870743274688720703125f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_2582 == 0.0f) ? 0.0f : _2583) : _2571))) : _2571);
        uint _2603 = _1172 ? asuint(_2601) : _2571;
        uint _2618 = _1172 ? 1065353216u : _2571;
        float _2619 = asfloat(_1172 ? asuint(((_2603 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_2603))) : _2570);
        float _2620 = asfloat(_1172 ? asuint(((_2599 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_2599))) : _2563);
        float _2621 = _2619 * _2620;
        uint _2627 = _1172 ? asuint(((_2619 == 0.0f) || (_2620 == 0.0f)) ? 0.0f : _2621) : _2563;
        uint _2628 = _1172 ? 2u : _2570;
        uint _2630 = (_2575 + _279);
        uint _2632 = (_2628 + _78);
        uint _2668 = uint(int(_2630) >> 3);
        uint _2670 = (_2630 & 7u);
        uint _2706 = uint(int(_2632) >> 3);
        uint _2708 = (_2632 & 7u);
        uint _2710 = (_2668 + _177);
        uint _2712 = (_2706 + _181);
        uint _2713 = 0u;
        uint _2714 = _434;
        uint _2727 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_2710, _2712), 0u)).x);
        bool _2728 = 4294967295u != _2727;
        uint _2743 = _2728 ? _364 : _2714;
        float _2771 = asfloat(_2743);
        float _2772 = asfloat(_2728 ? asuint(float(_2727)) : _2714);
        float _2773 = _2771 * _2772;
        bool _2783 = 255u < _2727;
        uint _2844;
        uint _2846;
        uint _2847;
        if (!_2728 || !_2783)
        {
            _2844 = _2670;
            _2846 = _2728 ? asuint(float(_2728 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_2710, _2712), 0u)).x) : _2713)) : _2713;
            _2847 = _2728 ? asuint(((_2771 == 0.0f) || (_2772 == 0.0f)) ? 0.0f : _2773) : _2714;
        }
        else
        {
            uint _2787 = 4294967040u + _2727;
            uint _2791 = uint((uint64_t(_2787) * _299) >> 32ull);
            uint _2794 = _2787 - (_2791 * _162);
            bool _2797 = _2728 && (_2783 && (_162 <= _2794));
            uint _2798 = _2797 ? (1u + _2791) : _2791;
            uint _2805 = (_2728 && (_2783 && (_162 <= (_2797 ? (_2794 - _162) : _2794)))) ? (1u + _2798) : _2798;
            uint _2806 = _2805 * _162;
            uint _2827 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_2787 - _2806)) + _2670, (_2805 << 3u) + _2708), 0u)).x);
            uint _2830 = shadow_atlas_class(_2827, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_2787 - _2806)) + _2670, (_2805 << 3u) + _2708), _293);
            float _2832 = float((_2827 >> 2u) & 255u);
            float _2836 = 0.01587301678955554962158203125f * _2832;
            _2844 = _2830;
            _2846 = asuint(float(_2830 & 255u));
            _2847 = asuint(_2836);
        }
        uint _2852 = (_2628 + _326);
        float _2853 = asfloat(_2618);
        float _2854 = _2853 * _1464;
        uint _2859 = asuint(((_2853 == 0.0f) || _1467) ? 0.0f : _2854);
        float _2874 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2((_2575 + _323), _2852), 0u)).x));
        float _2878 = 1.0f / _2874;
        float _2882 = abs(_2878);
        float _2883 = _917 * _2882;
        float _2890 = 1.0f / asfloat(asuint((_920 || (_2882 == 0.0f)) ? 0.0f : _2883));
        uint _2896 = asuint(mad(_1505, _2890, 1.0f));
        bool _2900 = abs(asfloat(_2896)) < asfloat(_2859);
        uint _2927 = _2900 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_2710, _2712), 0u)).x) : _2896;
        uint _2940 = _2900 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_2710, _2712), 0u)).x) : _2852;
        uint _2942 = _2900 ? (_1554 ? _2627 : 1065353216u) : _2627;
        float _2943 = asfloat(_2942);
        float _2945 = _2943 + asfloat(_2485);
        uint _2947 = _2900 ? asuint(_2945) : _2485;
        uint _2952 = _2900 ? asuint(float(_2927)) : _2844;
        float _2960 = asfloat(_2952);
        float _2961 = 0.0039215688593685626983642578125f * _2960;
        bool _2968 = (_2900 && ((256u > _2927) && (1u == (_2900 ? (1u & (_2900 ? ((_2900 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_2710, _2712), 0u)).x) : _2859) >> 2u) : _2859)) : _2859))));
        uint _2970 = _2900 ? (_2968 ? (_2900 ? asuint(float(_2940)) : _2896) : _2846) : _2896;
        uint _2971 = _2968 ? (_2900 ? asuint((_2960 == 0.0f) ? 0.0f : _2961) : _2859) : _2847;
        uint _2972 = _2900 ? _2971 : _2859;
        float _2973 = asfloat(_2970);
        uint _2977 = _2900 ? asuint(mad(_2973, _2943, asfloat(_2515))) : _2515;
        uint _2982 = _2900 ? asuint(mad(asfloat(_2972), _2943, asfloat(_2520))) : _2520;
        uint _2985 = _2970 | _2529;
        uint _2991 = _2900 ? asuint(((_2985 & 2147483647u) == 0u) ? asfloat(_2985) : min(_2973, asfloat(_2529))) : _2529;
        float _2992 = 0.79643714427947998046875f * _786;
        float _2997 = (-0.02762223966419696807861328125f) * _786;
        float _3003 = (-0.0f) - asfloat(_1126 ? asuint(_1607 ? 0.0f : _2992) : _2942);
        float _3011 = asfloat(_1126 ? asuint(mad(-0.02762223966419696807861328125f, _773, _3003)) : _2942);
        float _3012 = _757 * _3011;
        float _3018 = asfloat(_1126 ? asuint(mad(0.79643714427947998046875f, _773, asfloat(_1126 ? asuint(_1607 ? 0.0f : _2997) : _2972))) : _2972);
        float _3019 = _762 * _3018;
        uint _3025 = _1126 ? 1050357204u : _2942;
        uint _3029 = _1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_3011 == 0.0f)) ? 0.0f : _3012) : _2970))) : _2940;
        uint _3033 = _1126 ? 1061946032u : _2972;
        uint _3037 = _1172 ? 4294967295u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_3018 == 0.0f)) ? 0.0f : _3019) : _2972))) : _2970);
        float _3038 = asfloat(_1172 ? _797 : _3025);
        float _3039 = (-1.082021236419677734375f) * _3038;
        float _3044 = asfloat(_1172 ? _802 : _3033);
        float _3045 = (-1.082021236419677734375f) * _3044;
        float _3059 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_3038 == 0.0f) ? 0.0f : _3039) : _3025))) : _3025);
        uint _3062 = _1172 ? asuint(_3059) : _3025;
        float _3064 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_3044 == 0.0f) ? 0.0f : _3045) : _3033))) : _3033);
        uint _3066 = _1172 ? asuint(_3064) : _3033;
        uint _3081 = _1172 ? 1065353216u : _3033;
        float _3082 = asfloat(_1172 ? asuint(((_3066 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_3066))) : _3029);
        float _3083 = asfloat(_1172 ? asuint(((_3062 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_3062))) : _3025);
        float _3084 = _3082 * _3083;
        uint _3090 = _1172 ? asuint(((_3082 == 0.0f) || (_3083 == 0.0f)) ? 0.0f : _3084) : _3025;
        uint _3091 = _1172 ? 4294967295u : _3029;
        uint _3093 = (_3091 + _279);
        uint _3095 = (_3037 + _78);
        uint _3131 = uint(int(_3093) >> 3);
        uint _3133 = (_3093 & 7u);
        uint _3169 = uint(int(_3095) >> 3);
        uint _3171 = (_3095 & 7u);
        uint _3173 = (_3131 + _177);
        uint _3175 = (_3169 + _181);
        uint _3176 = 0u;
        uint _3177 = _434;
        uint _3190 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_3173, _3175), 0u)).x);
        bool _3191 = 4294967295u != _3190;
        uint _3206 = _3191 ? _364 : _3177;
        float _3234 = asfloat(_3206);
        float _3235 = asfloat(_3191 ? asuint(float(_3190)) : _3177);
        float _3236 = _3234 * _3235;
        bool _3246 = 255u < _3190;
        uint _3307;
        uint _3309;
        uint _3310;
        if (!_3191 || !_3246)
        {
            _3307 = _3133;
            _3309 = _3191 ? asuint(float(_3191 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_3173, _3175), 0u)).x) : _3176)) : _3176;
            _3310 = _3191 ? asuint(((_3234 == 0.0f) || (_3235 == 0.0f)) ? 0.0f : _3236) : _3177;
        }
        else
        {
            uint _3250 = 4294967040u + _3190;
            uint _3254 = uint((uint64_t(_3250) * _299) >> 32ull);
            uint _3257 = _3250 - (_3254 * _162);
            bool _3260 = _3191 && (_3246 && (_162 <= _3257));
            uint _3261 = _3260 ? (1u + _3254) : _3254;
            uint _3268 = (_3191 && (_3246 && (_162 <= (_3260 ? (_3257 - _162) : _3257)))) ? (1u + _3261) : _3261;
            uint _3269 = _3268 * _162;
            uint _3290 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_3250 - _3269)) + _3133, (_3268 << 3u) + _3171), 0u)).x);
            uint _3293 = shadow_atlas_class(_3290, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_3250 - _3269)) + _3133, (_3268 << 3u) + _3171), _293);
            float _3295 = float((_3290 >> 2u) & 255u);
            float _3299 = 0.01587301678955554962158203125f * _3295;
            _3307 = _3293;
            _3309 = asuint(float(_3293 & 255u));
            _3310 = asuint(_3299);
        }
        uint _3313 = (_3091 + _323);
        float _3316 = asfloat(_3081);
        float _3317 = _3316 * _1464;
        uint _3322 = asuint(((_3316 == 0.0f) || _1467) ? 0.0f : _3317);
        float _3337 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2(_3313, (_3037 + _326)), 0u)).x));
        float _3341 = 1.0f / _3337;
        float _3345 = abs(_3341);
        float _3346 = _917 * _3345;
        float _3353 = 1.0f / asfloat(asuint((_920 || (_3345 == 0.0f)) ? 0.0f : _3346));
        uint _3359 = asuint(mad(_1505, _3353, 1.0f));
        bool _3363 = abs(asfloat(_3359)) < asfloat(_3322);
        uint _3390 = _3363 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_3173, _3175), 0u)).x) : _3359;
        uint _3403 = _3363 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_3173, _3175), 0u)).x) : _3313;
        uint _3405 = _3363 ? (_1554 ? _3090 : 1065353216u) : _3090;
        float _3406 = asfloat(_3405);
        float _3408 = _3406 + asfloat(_2947);
        uint _3410 = _3363 ? asuint(_3408) : _2947;
        uint _3415 = _3363 ? asuint(float(_3390)) : _3307;
        float _3423 = asfloat(_3415);
        float _3424 = 0.0039215688593685626983642578125f * _3423;
        bool _3431 = (_3363 && ((256u > _3390) && (1u == (_3363 ? (1u & (_3363 ? ((_3363 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_3173, _3175), 0u)).x) : _3322) >> 2u) : _3322)) : _3322))));
        uint _3432 = _3431 ? (_3363 ? asuint(float(_3403)) : _3359) : _3309;
        uint _3433 = _3363 ? _3432 : _3359;
        uint _3435 = _3363 ? (_3431 ? (_3363 ? asuint((_3423 == 0.0f) ? 0.0f : _3424) : _3322) : _3310) : _3322;
        float _3436 = asfloat(_3433);
        uint _3440 = _3363 ? asuint(mad(_3436, _3406, asfloat(_2977))) : _2977;
        uint _3445 = _3363 ? asuint(mad(asfloat(_3435), _3406, asfloat(_2982))) : _2982;
        uint _3448 = _3433 | _2991;
        uint _3454 = _3363 ? asuint(((_3448 & 2147483647u) == 0u) ? asfloat(_3448) : min(_3436, asfloat(_2991))) : _2991;
        float _3455 = 0.468128502368927001953125f * _773;
        float _3460 = 0.468128502368927001953125f * _786;
        float _3465 = (-0.0f) - asfloat(_1126 ? asuint(_1129 ? 0.0f : _3455) : _3405);
        float _3471 = (-0.0f) - asfloat(_1126 ? asuint(_1607 ? 0.0f : _3460) : _3435);
        float _3476 = asfloat(_1126 ? asuint(mad(0.56900775432586669921875f, _786, _3465)) : _3405);
        float _3477 = _757 * _3476;
        float _3483 = asfloat(_1126 ? asuint(mad(-0.56900775432586669921875f, _773, _3471)) : _3435);
        float _3484 = _762 * _3483;
        uint _3490 = _1126 ? 1052373454u : _3405;
        uint _3494 = _1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_3476 == 0.0f)) ? 0.0f : _3477) : _3433))) : _3403;
        uint _3498 = _1126 ? 1060937907u : _3435;
        uint _3502 = _1172 ? 1u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_3483 == 0.0f)) ? 0.0f : _3484) : _3435))) : _3433);
        float _3503 = asfloat(_1172 ? _797 : _3490);
        float _3504 = (-1.082021236419677734375f) * _3503;
        float _3509 = asfloat(_1172 ? _802 : _3498);
        float _3510 = (-1.082021236419677734375f) * _3509;
        float _3524 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_3503 == 0.0f) ? 0.0f : _3504) : _3490))) : _3490);
        uint _3526 = _1172 ? asuint(_3524) : _3490;
        float _3528 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_3509 == 0.0f) ? 0.0f : _3510) : _3498))) : _3498);
        uint _3530 = _1172 ? asuint(_3528) : _3498;
        uint _3545 = _1172 ? 1065353216u : _3498;
        float _3546 = asfloat(_1172 ? asuint(((_3530 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_3530))) : _3494);
        float _3547 = asfloat(_1172 ? asuint(((_3526 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_3526))) : _3490);
        float _3548 = _3546 * _3547;
        uint _3554 = _1172 ? asuint(((_3546 == 0.0f) || (_3547 == 0.0f)) ? 0.0f : _3548) : _3490;
        uint _3555 = _1172 ? 1u : _3494;
        uint _3557 = (_3555 + _279);
        uint _3559 = (_3502 + _78);
        uint _3595 = uint(int(_3557) >> 3);
        uint _3597 = (_3557 & 7u);
        uint _3633 = uint(int(_3559) >> 3);
        uint _3635 = (_3559 & 7u);
        uint _3637 = (_3595 + _177);
        uint _3639 = (_3633 + _181);
        uint _3640 = 0u;
        uint _3641 = _434;
        uint _3654 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_3637, _3639), 0u)).x);
        bool _3655 = 4294967295u != _3654;
        uint _3670 = _3655 ? _364 : _3641;
        float _3698 = asfloat(_3670);
        float _3699 = asfloat(_3655 ? asuint(float(_3654)) : _3641);
        float _3700 = _3698 * _3699;
        bool _3710 = 255u < _3654;
        uint _3771;
        uint _3773;
        uint _3774;
        if (!_3655 || !_3710)
        {
            _3771 = _3597;
            _3773 = _3655 ? asuint(float(_3655 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_3637, _3639), 0u)).x) : _3640)) : _3640;
            _3774 = _3655 ? asuint(((_3698 == 0.0f) || (_3699 == 0.0f)) ? 0.0f : _3700) : _3641;
        }
        else
        {
            uint _3714 = 4294967040u + _3654;
            uint _3718 = uint((uint64_t(_3714) * _299) >> 32ull);
            uint _3721 = _3714 - (_3718 * _162);
            bool _3724 = _3655 && (_3710 && (_162 <= _3721));
            uint _3725 = _3724 ? (1u + _3718) : _3718;
            uint _3732 = (_3655 && (_3710 && (_162 <= (_3724 ? (_3721 - _162) : _3721)))) ? (1u + _3725) : _3725;
            uint _3733 = _3732 * _162;
            uint _3754 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_3714 - _3733)) + _3597, (_3732 << 3u) + _3635), 0u)).x);
            uint _3757 = shadow_atlas_class(_3754, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_3714 - _3733)) + _3597, (_3732 << 3u) + _3635), _293);
            float _3759 = float((_3754 >> 2u) & 255u);
            float _3763 = 0.01587301678955554962158203125f * _3759;
            _3771 = _3757;
            _3773 = asuint(float(_3757 & 255u));
            _3774 = asuint(_3763);
        }
        uint _3777 = (_3555 + _323);
        float _3780 = asfloat(_3545);
        float _3781 = _3780 * _1464;
        uint _3786 = asuint(((_3780 == 0.0f) || _1467) ? 0.0f : _3781);
        float _3801 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2(_3777, (_3502 + _326)), 0u)).x));
        float _3805 = 1.0f / _3801;
        float _3809 = abs(_3805);
        float _3810 = _917 * _3809;
        float _3817 = 1.0f / asfloat(asuint((_920 || (_3809 == 0.0f)) ? 0.0f : _3810));
        uint _3823 = asuint(mad(_1505, _3817, 1.0f));
        bool _3827 = abs(asfloat(_3823)) < asfloat(_3786);
        uint _3854 = _3827 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_3637, _3639), 0u)).x) : _3823;
        uint _3867 = _3827 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_3637, _3639), 0u)).x) : _3777;
        uint _3869 = _3827 ? (_1554 ? _3554 : 1065353216u) : _3554;
        float _3870 = asfloat(_3869);
        float _3872 = _3870 + asfloat(_3410);
        uint _3874 = _3827 ? asuint(_3872) : _3410;
        uint _3879 = _3827 ? asuint(float(_3854)) : _3771;
        float _3887 = asfloat(_3879);
        float _3888 = 0.0039215688593685626983642578125f * _3887;
        bool _3895 = (_3827 && ((256u > _3854) && (1u == (_3827 ? (1u & (_3827 ? ((_3827 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_3637, _3639), 0u)).x) : _3786) >> 2u) : _3786)) : _3786))));
        uint _3896 = _3895 ? (_3827 ? asuint(float(_3867)) : _3823) : _3773;
        uint _3897 = _3827 ? _3896 : _3823;
        uint _3899 = _3827 ? (_3895 ? (_3827 ? asuint((_3887 == 0.0f) ? 0.0f : _3888) : _3786) : _3774) : _3786;
        float _3900 = asfloat(_3897);
        uint _3904 = _3827 ? asuint(mad(_3900, _3870, asfloat(_3440))) : _3440;
        uint _3909 = _3827 ? asuint(mad(asfloat(_3899), _3870, asfloat(_3445))) : _3445;
        uint _3912 = _3897 | _3454;
        uint _3918 = _3827 ? asuint(((_3912 & 2147483647u) == 0u) ? asfloat(_3912) : min(_3900, asfloat(_3454))) : _3454;
        float _3919 = 0.8035190105438232421875f * _786;
        float _3924 = (-0.547572433948516845703125f) * _786;
        float _3930 = (-0.0f) - asfloat(_1126 ? asuint(_1607 ? 0.0f : _3919) : _3869);
        float _3938 = asfloat(_1126 ? asuint(mad(-0.547572433948516845703125f, _773, _3930)) : _3869);
        float _3939 = _757 * _3938;
        float _3945 = asfloat(_1126 ? asuint(mad(0.8035190105438232421875f, _773, asfloat(_1126 ? asuint(_1607 ? 0.0f : _3924) : _3899))) : _3899);
        float _3946 = _762 * _3945;
        uint _3952 = _1126 ? 1040364752u : _3869;
        uint _3959 = _1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_3945 == 0.0f)) ? 0.0f : _3946) : _3899))) : _3867;
        uint _3960 = _1126 ? 1064889446u : _3899;
        uint _3964 = _1172 ? 1u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_3938 == 0.0f)) ? 0.0f : _3939) : _3897))) : _3897);
        float _3965 = asfloat(_1172 ? _797 : _3952);
        float _3966 = (-1.082021236419677734375f) * _3965;
        float _3971 = asfloat(_1172 ? _802 : _3960);
        float _3972 = (-1.082021236419677734375f) * _3971;
        float _3986 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_3965 == 0.0f) ? 0.0f : _3966) : _3952))) : _3952);
        uint _3988 = _1172 ? asuint(_3986) : _3952;
        float _3990 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_3971 == 0.0f) ? 0.0f : _3972) : _3960))) : _3960);
        uint _3992 = _1172 ? asuint(_3990) : _3960;
        uint _4007 = _1172 ? 1065353216u : _3960;
        float _4008 = asfloat(_1172 ? asuint(((_3992 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_3992))) : _3959);
        float _4009 = asfloat(_1172 ? asuint(((_3988 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_3988))) : _3952);
        float _4010 = _4008 * _4009;
        uint _4016 = _1172 ? asuint(((_4008 == 0.0f) || (_4009 == 0.0f)) ? 0.0f : _4010) : _3952;
        uint _4017 = _1172 ? 4294967295u : _3959;
        uint _4019 = (_3964 + _279);
        uint _4021 = (_4017 + _78);
        uint _4057 = uint(int(_4019) >> 3);
        uint _4059 = (_4019 & 7u);
        uint _4095 = uint(int(_4021) >> 3);
        uint _4097 = (_4021 & 7u);
        uint _4099 = (_4057 + _177);
        uint _4101 = (_4095 + _181);
        uint _4102 = 0u;
        uint _4103 = _434;
        uint _4116 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_4099, _4101), 0u)).x);
        bool _4117 = 4294967295u != _4116;
        uint _4132 = _4117 ? _364 : _4103;
        float _4160 = asfloat(_4132);
        float _4161 = asfloat(_4117 ? asuint(float(_4116)) : _4103);
        float _4162 = _4160 * _4161;
        bool _4172 = 255u < _4116;
        uint _4233;
        uint _4234;
        uint _4235;
        uint _4236;
        if (!_4117 || !_4172)
        {
            _4233 = _4059;
            _4234 = _4097;
            _4235 = _4117 ? asuint(float(_4117 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_4099, _4101), 0u)).x) : _4102)) : _4102;
            _4236 = _4117 ? asuint(((_4160 == 0.0f) || (_4161 == 0.0f)) ? 0.0f : _4162) : _4103;
        }
        else
        {
            uint _4176 = 4294967040u + _4116;
            uint _4180 = uint((uint64_t(_4176) * _299) >> 32ull);
            uint _4183 = _4176 - (_4180 * _162);
            bool _4186 = _4117 && (_4172 && (_162 <= _4183));
            uint _4187 = _4186 ? (1u + _4180) : _4180;
            uint _4194 = (_4117 && (_4172 && (_162 <= (_4186 ? (_4183 - _162) : _4183)))) ? (1u + _4187) : _4187;
            uint _4216 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_4176 - (_4194 * _162))) + _4059, (_4194 << 3u) + _4097), 0u)).x);
            uint _4219 = shadow_atlas_class(_4216, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_4176 - (_4194 * _162))) + _4059, (_4194 << 3u) + _4097), _293);
            float _4221 = float((_4216 >> 2u) & 255u);
            float _4225 = 0.01587301678955554962158203125f * _4221;
            _4233 = _4219;
            _4234 = asuint(_4225);
            _4235 = asuint(float(_4219 & 255u));
            _4236 = asuint(_4225);
        }
        uint _4240 = (_4017 + _326);
        float _4241 = asfloat(_4007);
        float _4242 = _4241 * _1464;
        uint _4247 = asuint(((_4241 == 0.0f) || _1467) ? 0.0f : _4242);
        float _4262 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2((_3964 + _323), _4240), 0u)).x));
        float _4266 = 1.0f / _4262;
        float _4270 = abs(_4266);
        float _4271 = _917 * _4270;
        float _4278 = 1.0f / asfloat(asuint((_920 || (_4270 == 0.0f)) ? 0.0f : _4271));
        uint _4284 = asuint(mad(_1505, _4278, 1.0f));
        bool _4288 = abs(asfloat(_4284)) < asfloat(_4247);
        uint _4315 = _4288 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_4099, _4101), 0u)).x) : _4284;
        uint _4328 = _4288 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_4099, _4101), 0u)).x) : _4240;
        uint _4330 = _4288 ? (_1554 ? _4016 : 1065353216u) : _4016;
        float _4331 = asfloat(_4330);
        float _4333 = _4331 + asfloat(_3874);
        uint _4335 = _4288 ? asuint(_4333) : _3874;
        uint _4340 = _4288 ? asuint(float(_4315)) : _4233;
        float _4348 = asfloat(_4340);
        float _4349 = 0.0039215688593685626983642578125f * _4348;
        bool _4356 = (_4288 && ((256u > _4315) && (1u == (_4288 ? (1u & (_4288 ? ((_4288 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_4099, _4101), 0u)).x) : _4247) >> 2u) : _4247)) : _4247))));
        uint _4358 = _4288 ? (_4356 ? (_4288 ? asuint(float(_4328)) : _4284) : _4235) : _4284;
        uint _4360 = _4288 ? (_4356 ? (_4288 ? asuint((_4348 == 0.0f) ? 0.0f : _4349) : _4247) : _4236) : _4247;
        float _4361 = asfloat(_4358);
        uint _4365 = _4288 ? asuint(mad(_4361, _4331, asfloat(_3904))) : _3904;
        uint _4370 = _4288 ? asuint(mad(asfloat(_4360), _4331, asfloat(_3909))) : _3909;
        uint _4373 = _4358 | _3918;
        uint _4379 = _4288 ? asuint(((_4373 & 2147483647u) == 0u) ? asfloat(_4373) : min(_4361, asfloat(_3918))) : _3918;
        float _4380 = 0.0500929355621337890625f * _773;
        float _4385 = 0.537361204624176025390625f * _773;
        uint _4393 = _1126 ? asuint(mad(0.537361204624176025390625f, _786, asfloat(_1126 ? asuint(_1129 ? 0.0f : _4380) : _4330))) : _4330;
        float _4395 = (-0.0f) - asfloat(_1126 ? asuint(_1129 ? 0.0f : _4385) : _774);
        float _4399 = asfloat(_4393);
        float _4400 = _757 * _4399;
        float _4406 = asfloat(_1126 ? asuint(mad(0.0500929355621337890625f, _786, _4395)) : _774);
        float _4407 = _762 * _4406;
        uint _4413 = _1126 ? 1057976426u : _763;
        uint _4420 = _1126 ? uint(int(asfloat(_1126 ? asuint((_800 || (_4406 == 0.0f)) ? 0.0f : _4407) : _787))) : _787;
        uint _4421 = _1126 ? 1057630512u : _759;
        float _4423 = asfloat(_4421);
        float _4424 = _4423 * _4423;
        float _4429 = asfloat(_4413);
        float _4430 = _4429 * _4429;
        uint _4435 = _1172 ? 4294967295u : (_1126 ? uint(int(asfloat(_1126 ? asuint((_795 || (_4399 == 0.0f)) ? 0.0f : _4400) : _759))) : _774);
        float _4436 = asfloat(_1172 ? asuint(_4424) : _4421);
        float _4437 = (-1.082021236419677734375f) * _4436;
        float _4442 = asfloat(_1172 ? asuint(_4430) : _4413);
        float _4443 = (-1.082021236419677734375f) * _4442;
        float _4457 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_4436 == 0.0f) ? 0.0f : _4437) : _4421))) : _4421);
        uint _4459 = _1172 ? asuint(_4457) : _4421;
        float _4461 = 0.4723665714263916015625f - asfloat(_1172 ? asuint(exp2(asfloat(_1172 ? asuint((_4442 == 0.0f) ? 0.0f : _4443) : _4413))) : _4413);
        uint _4463 = _1172 ? asuint(_4461) : _4413;
        float _4479 = asfloat(_1172 ? asuint(((_4463 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_4463))) : _4413);
        float _4480 = asfloat(_1172 ? asuint(((_4459 & 2147483647u) == 0u) ? 0.0f : max(0.0f, asfloat(_4459))) : _4420);
        float _4481 = _4479 * _4480;
        uint _4488 = _1172 ? 1u : _4420;
        uint _4490 = (_4435 + _279);
        uint _4492 = (_4488 + _78);
        uint _4528 = uint(int(_4490) >> 3);
        uint _4530 = (_4490 & 7u);
        uint _4566 = uint(int(_4492) >> 3);
        uint lastLocalY = (_4492 & 7u);
        uint _4570 = (_4528 + _177);
        uint _4572 = (_4566 + _181);
        uint _4573 = 0u;
        uint _4574 = _434;
        uint _4587 = asuint(heap_Texture2D_float4(min(tl_1_192, 999999u)).Load(int3(uint2(_4570, _4572), 0u)).x);
        bool _4588 = 4294967295u != _4587;
        float _4607 = asfloat(_4588 ? asuint(float(_4587)) : _4234);
        float _4608 = asfloat(_4588 ? _364 : _4574);
        float _4609 = _4607 * _4608;
        bool _4619 = 255u < _4587;
        uint _4680;
        uint _4681;
        if (!_4588 || !_4619)
        {
            _4680 = _4588 ? asuint(float(_4588 ? asuint(heap_Texture2D_float4(min(tl_1_32, 999999u)).Load(int3(uint2(_4570, _4572), 0u)).x) : _4573)) : _4573;
            _4681 = _4588 ? asuint(((_4607 == 0.0f) || (_4608 == 0.0f)) ? 0.0f : _4609) : _4574;
        }
        else
        {
            uint _4623 = 4294967040u + _4587;
            uint _4627 = uint((uint64_t(_4623) * _299) >> 32ull);
            uint _4630 = _4623 - (_4627 * _162);
            bool _4634 = _4588 && (_4619 && (_162 <= _4630));
            uint _4635 = _4634 ? (1u + _4627) : _4627;
            uint _4641 = (_4588 && (_4619 && (_162 <= (_4634 ? (_4630 - _162) : _4630)))) ? (1u + _4635) : _4635;
            uint _4663 = asuint(heap_Texture2D_float4(min(tl_1_128, 999999u)).Load(int3(uint2((_293 * (_4623 - (_4641 * _162))) + _4530, (_4641 << 3u) + lastLocalY), 0u)).x);
            uint _4666 = shadow_atlas_class(_4663, heap_Texture2D_float4(min(tl_1_128, 999999u)), uint2((_293 * (_4623 - (_4641 * _162))) + _4530, (_4641 << 3u) + lastLocalY), _293);
            float _4668 = float((_4663 >> 2u) & 255u);
            float _4672 = 0.01587301678955554962158203125f * _4668;
            _4680 = asuint(float(_4666 & 255u));
            _4681 = asuint(_4672);
        }
        float _4686 = asfloat(_1172 ? 1065353216u : _4421);
        float _4687 = _4686 * _1464;
        uint _4692 = asuint(((_4686 == 0.0f) || _1467) ? 0.0f : _4687);
        float _4707 = _914 - asfloat(asuint(heap_Texture2D_float4(min(tl_0_3520, 999999u)).Load(int3(uint2((_4435 + _323), (_4488 + _326)), 0u)).x));
        float _4711 = 1.0f / _4707;
        float _4715 = abs(_4711);
        float _4716 = _917 * _4715;
        float _4723 = 1.0f / asfloat(asuint((_920 || (_4715 == 0.0f)) ? 0.0f : _4716));
        uint _4729 = asuint(mad(_1505, _4723, 1.0f));
        bool _4733 = abs(asfloat(_4729)) < asfloat(_4692);
        uint _4760 = _4733 ? asuint(heap_Texture2D_float4(min(tl_1_96, 999999u)).Load(int3(uint2(_4570, _4572), 0u)).x) : _326;
        uint _4782 = _4733 ? asuint(float(_4733 ? asuint(heap_Texture2D_float4(min(tl_1_224, 999999u)).Load(int3(uint2(_4570, _4572), 0u)).x) : _4570)) : _4570;
        float _4785 = asfloat(_4733 ? asuint(float(_4760)) : _4572);
        float _4786 = 0.0039215688593685626983642578125f * _4785;
        uint _4792 = _4733 ? (_1554 ? (_1172 ? asuint(((_4479 == 0.0f) || (_4480 == 0.0f)) ? 0.0f : _4481) : _4413) : 1065353216u) : _4572;
        float _4794 = asfloat(_4792);
        float _4796 = _4794 + asfloat(_4335);
        bool _4801 = (_4733 && ((256u > _4760) && (1u == (_4733 ? (1u & (_4733 ? ((_4733 ? asuint(heap_Texture2D_float4(min(tl_1_64, 999999u)).Load(int3(uint2(_4570, _4572), 0u)).x) : _4729) >> 2u) : _4729)) : _4729))));
        uint _4803 = _4733 ? (_4801 ? _4782 : _4680) : _326;
        uint _4804 = _4801 ? (_4733 ? asuint((_4785 == 0.0f) ? 0.0f : _4786) : _4692) : _4681;
        uint _4805 = _4733 ? _4804 : _4729;
        float _4806 = asfloat(_4803);
        uint _4818 = _4803 | _4379;
        uint _4824 = _4733 ? asuint(((_4818 & 2147483647u) == 0u) ? asfloat(_4818) : min(_4806, asfloat(_4379))) : _4379;
        float _4825 = asfloat(_4733 ? asuint(_4796) : _4335);
        float _4826 = 1.0f / _4825;
        float _4835 = asfloat(_4733 ? asuint(mad(asfloat(_4805), _4794, asfloat(_4370))) : _4370);
        float _4836 = _4826 * _4835;
        bool _4837 = _4826 == 0.0f;
        float _4843 = asfloat(_4733 ? asuint(mad(_4806, _4794, asfloat(_4365))) : _4365);
        float _4844 = _4826 * _4843;
        bool _4850 = (0.0f == _4825);
        _4852 = _4850 ? _434 : asuint((_4837 || (_4835 == 0.0f)) ? 0.0f : _4836);
        float _5355 = 0.5f + asfloat(_4850 ? _482 : asuint((_4837 || (_4843 == 0.0f)) ? 0.0f : _4844));
        classBits = (0.0f == asfloat(_4824)) ? 0u : min(3u, uint(_5355));
    }

    xch[_335] = _4852;
    GroupMemoryBarrierWithGroupSync();
    if (_925)
        return;

    // Keep the console's operand order, including the first neighbor + self.
    float value = asfloat(_4852);
    if (_664 && (10.0f < _544))
    {
        uint x = _73;
        uint y = _78;
        uint left = max(x, 2u) - 2u;
        uint right = min(x + 2u, 7u);
        uint up = (max(y, 2u) - 2u) << 3u;
        uint down = min(y + 2u, 7u) << 3u;
        uint row = y << 3u;
        value = asfloat(xch[row + left]) + value;
        value = asfloat(xch[row + right]) + value;
        value = asfloat(xch[down + x]) + value;
        value = asfloat(xch[up + x]) + value;
        value = asfloat(xch[up + left]) + value;
        value = asfloat(xch[down + right]) + value;
        value = asfloat(xch[down + left]) + value;
        value = (asfloat(xch[up + right]) + value) * (1.0f / 9.0f);
    }
    uint packed = shadow_atlas_pack(uint(mad(63.0f, value, 0.5f)), classBits, uint2(_328 + _279, _327 + _78), _293);
    heap_RWTexture2D_float4(min(tl_1_288, 999999u))[uint2(_328 + _279, _327 + _78)] = asfloat(packed).xxxx;
}

[WaveSize(32)]
[numthreads(64, 1, 1)]
void main(SPIRV_Cross_Input stage_input)
{
    gl_WorkGroupID = stage_input.gl_WorkGroupID;
    gl_LocalInvocationIndex = stage_input.gl_LocalInvocationIndex;
    comp_main();
}
