// From EngineHook 3.5.0 (GPL-3.0-or-later): what each repair does and for which program. The machine code is Tequila's own.
//! The rows of [`crate::corrections`] that the pack's own translation takes: the same change, in the console's code of the program.
//!
//! The pack's programs are bound as `larp-shader` binds them, and no other backend may stand in for it (`docs/EH_DECOMPILER_ABI_MAP.md`). So a
//! program is repaired in front of the translation, in its container: each of its forms comes out with the repair, and binds what it bound.
//!
//! Only rows whose programs are right by themselves are here. Left out:
//!
//! * `ray-records`, `probe-rays` with `probe-hits`, `lamp-tiles` with `fog-lamp-tiles`: they change what one program writes and another reads, and
//!   the renderer and `shaders/replace` have programs of their own for some of them, which would go on with the old form;
//! * `cutout-shadows`, `untraced-neighbours`, `moving-light`, and one program of `skin-tiles` and one of `probe-depths`: those are ours already.
//!   (Fog in lights that move is filtered by the renderer, `render/smooth/fog.rs`);
//! * `drop-fade`: without somebody who gives the program a constant of 1 it changes nothing.

use std::borrow::Cow;

use larp_shader::{FourCC, gfx10};

use crate::corrections::Asked;

/// Words `put` in the place of the program's own `has` at byte `at`.
struct Edit {
    at: usize,
    has: &'static [u32],
    put: Vec<u32>,
}

/// A repair of one program.
struct Repair {
    /// The container's BLAKE3.
    container: [u8; 32],
    /// The row of [`crate::corrections`] it is.
    row: &'static str,
    edits: fn() -> Vec<Edit>,
    /// The vector registers the program has then; 0: those it had.
    vgprs: u32,
    /// How many bytes more of group memory.
    memory: u32,
}

const fn bytes(hex: &str) -> [u8; 32] {
    let hex = hex.as_bytes();
    assert!(hex.len() == 64);
    let mut out = [0; 32];
    let mut n = 0;
    while n < 64 {
        let digit = match hex[n] {
            c @ b'0'..=b'9' => c - b'0',
            c @ b'a'..=b'f' => c - b'a' + 10,
            _ => panic!("no digit"),
        };
        out[n / 2] = out[n / 2] << 4 | digit;
        n += 1;
    }
    out
}

const fn repair(container: &str, row: &'static str, edits: fn() -> Vec<Edit>) -> Repair {
    Repair { container: bytes(container), row, edits, vgprs: 0, memory: 0 }
}

static REPAIRS: [Repair; 11] = [
    repair("4078fdca31351a73309d1fc78b2f6394753473258590509a349b0c8f05ac21fd", "turned-probes", turned_probes),
    repair("0606143b82b98517107dc4db8bfdd9476ca4f7712056ba598e0fc54c5b0b7609", "skin-tiles", || skin_compute(0x14c0, 0x14e4)),
    repair("71467c35bb721a2412465c2a3912be243ec9072eb3a9bbf86c7dd51072f1d361", "skin-tiles", || skin_compute(0x14c0, 0x14e4)),
    repair("eb0509de8210a2ee9cae1a969e37991c0e429158101f4412338a91fd95485a71", "skin-tiles", || skin_compute(0x14d8, 0x14fc)),
    repair("3fda18401a281695eabfc3946a303683b5371566de6e852e7933ed17a20f1a03", "skin-tiles", skin_pixel),
    Repair { memory: MORE, ..repair("5ed77e9e8f084deae69997ad1612b9a46642aea9bbd316824a8b8cccf66cb0ca", "light-texels", light_texels) },
    Repair { vgprs: 43, ..repair("b538852f58c993071d421cf8f0a279646fe640f20b6982fb305c1b643a1bcd51", "probe-depths", probe_depths) },
    Repair { vgprs: 27, ..repair("9453de2c1f865e27dfe1c7f7ea312c71edee25dd453af654f0e2dadd807018f3", "steady-halos", steady_halos) },
    repair("d98ec8f21a943f44587cda12f75a891eb01e7563a36e02f07345fdf013070f6a", "water-texel", || water_speed(0x47c, &[0xF424_009E, 0xFA00_0018], [0x498, 0x4ac])),
    repair("ee153b918d4ef2c917942c58d8fee2ee0d735a8b356648926bc878d574ff21a8", "water-texel", || water_speed(0x484, &[0xF424_00A2, 0xFA00_0018], [0x4a4, 0x4b0])),
    repair("92b4790eb4c29f6d97367288b62466152f228e62093fe90f5fc60a4d0feb23e0", "water-texel", water_height),
];

/// A literal behind the instruction, as an operand.
const LIT: u32 = 255;
const VCC: u32 = 106;
const EXEC: u32 = 126;
const F1: u32 = 242;
const fn v(n: u32) -> u32 {
    256 + n
}
/// A small whole number as an operand.
const fn k(n: u32) -> u32 {
    assert!(n <= 64);
    128 + n
}
const MINUS_1: u32 = 193;

const fn sop2(op: u32, to: u32, a: u32, b: u32) -> u32 {
    0x8000_0000 | op << 23 | to << 16 | b << 8 | a
}
const fn vop1(op: u32, to: u32, a: u32) -> u32 {
    0x7E00_0000 | to << 17 | op << 9 | a
}
/// Its answer is in VCC; `b` is a vector register's number.
const fn vopc(op: u32, a: u32, b: u32) -> u32 {
    0x7C00_0000 | op << 17 | b << 9 | a
}
/// `b` is a vector register's number.
const fn vop2(op: u32, to: u32, a: u32, b: u32) -> u32 {
    op << 25 | to << 17 | b << 9 | a
}
const fn vop3(op: u32, to: u32) -> u32 {
    0xD400_0000 | op << 16 | to
}
const fn of(a: u32, b: u32, c: u32) -> u32 {
    a | b << 9 | c << 18
}
const fn s_cmp_lt_u32(a: u32, b: u32) -> u32 {
    0xBF0A_0000 | b << 8 | a
}
const fn s_cmp_eq_u32(a: u32, b: u32) -> u32 {
    0xBF06_0000 | b << 8 | a
}

const S_ADD_I32: u32 = 0x02;
const S_SUB_I32: u32 = 0x03;
const S_CSELECT_B32: u32 = 0x0A;
const S_CSELECT_B64: u32 = 0x0B;
const S_MUL_I32: u32 = 0x26;
const S_NOP: u32 = 0xBF80_0000;
/// Until every picture is read.
const WAIT_IMAGES: u32 = 0xBF8C_3F70;

const MOV: u32 = 0x01;
const READFIRSTLANE: u32 = 0x02;
const CVT_F32_U32: u32 = 0x06;
const RCP: u32 = 0x2A;
const CNDMASK: u32 = 0x01;
const SUB: u32 = 0x04;
const MUL: u32 = 0x08;
const MIN: u32 = 0x0F;
const MAX: u32 = 0x10;
const LSHRREV: u32 = 0x16;
const AND: u32 = 0x1B;
const OR: u32 = 0x1C;
const XOR: u32 = 0x1D;
/// The two-operand ones in the long form.
const LONG: u32 = 0x100;
const CMP_NE_U32: u32 = 0xC5;
const BFE_U32: u32 = 0x148;
const FMA: u32 = 0x14B;

/// v16 is the weight of a direction, 0 where a probe looks past it. Never quite 0: see `corrections/turned_probes.rs`.
fn turned_probes() -> Vec<Edit> {
    vec![Edit { at: 0x6dc, has: &[0x0E22_210F], put: vec![vop2(MAX, 16, LIT, 16), 1e-25f32.to_bits(), 0x0E22_210F] }]
}

/// v43 and v44 were the numbers of tiles across and down, whole ones, and are the picture's size (s64, s65) over 16.
fn skin_compute(across: usize, down: usize) -> Vec<Edit> {
    let sixteenth = |to: u32, size: u32| vec![vop3(LONG + MUL, to), of(LIT, size, 0), (1f32 / 16.0).to_bits()];
    vec![Edit { at: across, has: &[0x7E56_0C06], put: sixteenth(43, 64) }, Edit { at: down, has: &[0x7E58_0C07], put: sixteenth(44, 65) }]
}

/// The same with v38 across and v43 down, and the size in s32 and s33.
fn skin_pixel() -> Vec<Edit> {
    let sixteenth = |to: u32, size: u32| vec![vop3(LONG + MUL, to), of(LIT, size, 0), (1f32 / 16.0).to_bits()];
    vec![Edit { at: 0x1604, has: &[0x7E56_0C03], put: sixteenth(43, 33) }, Edit { at: 0x166c, has: &[0x7E4C_0C02], put: sixteenth(38, 32) }]
}

/// How much further behind the sums of the light cache stand with room for 32 by 32 texels of 12 bytes, not 16 by 16.
const MORE: u32 = (32 * 32 - 16 * 16) * 12;

/// A row of texels starts 32 behind the one before, and the sums stand behind all of them.
fn light_texels() -> Vec<Edit> {
    // `v_lshl_add_u32`: the row times 16, and the column. (Times 32.)
    let rows = [
        (0x2bc, &[0xD746_0027, 0x04A1_0927]),
        (0x28b4, &[0xD746_001A, 0x0469_091B]),
        (0x2acc, &[0xD746_001A, 0x0469_091B]),
        (0x3284, &[0xD746_0019, 0x0465_091A]),
        (0x349c, &[0xD746_0019, 0x0465_091A]),
    ];
    let rows = rows.map(|(at, has)| Edit { at, has, put: vec![has[0], has[1] + (1 << 9)] });
    // Where the sums start, in the last word of each.
    let sums: [(usize, &[u32]); 18] = [
        (0x674, &[0xB002_0C00]), // s_movk_i32 s2
        (0x690, &[0x4A12_48FF, 0x1100]),
        (0x698, &[0x4A06_48FF, 0xF00]),
        (0x6a0, &[0x4A0C_48FF, 0xD00]),
        (0xb94, &[0x4A48_14FF, 0xD00]),
        (0xb9c, &[0x4A40_14FF, 0xF00]),
        (0xba4, &[0x4A38_14FF, 0x1100]),
        (0xbac, &[0xD746_0018, 0x03FD_050B, 0xC00]),
        (0xfdc, &[0x4A48_14FF, 0xD00]),
        (0xfe4, &[0x4A40_14FF, 0xF00]),
        (0xfec, &[0x4A38_14FF, 0x1100]),
        (0xff4, &[0xD746_0018, 0x03FD_050B, 0xC00]),
        (0x1424, &[0x4A48_14FF, 0xD00]),
        (0x142c, &[0x4A40_14FF, 0xF00]),
        (0x1434, &[0x4A38_14FF, 0x1100]),
        (0x143c, &[0xD746_0018, 0x03FD_050B, 0xC00]),
        (0x18c4, &[0x7E0E_02FF, 0x1000]),
        (0x18cc, &[0x7E0C_02FF, 0xC00]),
    ];
    let sums = sums.map(|(at, has)| {
        let mut put = has.to_vec();
        *put.last_mut().expect("a word") += MORE;
        Edit { at, has, put }
    });
    let mut all: Vec<Edit> = rows.into_iter().chain(sums).collect();
    all.sort_unstable_by_key(|e| e.at);
    all
}

/// s74: the pixels of a cell's side. v0, v1: the cell, and v8, v11 its first pixel. v10: at which pixel of its 16 by 16 the nearest depth is (bytes 3
/// and 2) and the farthest (1 and 0). v13, v14: 1 where the probe is far from either. v38 to v42 and s94 to s99 are free.
///
/// A cell smaller than 16 pixels asks the texel it lies in, and goes to a pixel only where that is in the cell itself.
fn probe_depths() -> Vec<Edit> {
    let small = |to: u32| [s_cmp_lt_u32(74, k(16)), sop2(S_CSELECT_B64, to, EXEC, k(0))];
    let pick = |to: u32, no: u32, yes: u32, when: u32| [vop3(LONG + CNDMASK, to), of(no, yes, when)];
    let byte = |to: u32, from: u32| [vop3(BFE_U32, to), of(v(10), k(from), k(8))];
    let mut texel = small(VCC).to_vec();
    texel.extend([
        vop2(LSHRREV, 38, k(4), 8),
        vop2(LSHRREV, 39, k(4), 11),
        vop2(CNDMASK, 38, v(0), 38),
        vop2(CNDMASK, 39, v(1), 39),
        0xF000_1108, // image_load v10, v[38:39], s[8:15]
        0x0002_0A26,
    ]);
    let mut pixels = vec![
        sop2(S_SUB_I32, 94, k(16), 74), // the bits that say in which cell of the 16 pixels a place is
        sop2(S_ADD_I32, 95, 74, MINUS_1),
        sop2(S_MUL_I32, 95, 95, LIT), // and those of the place in the cell, for all four bytes
        0x0101_0101,
    ];
    pixels.extend(small(96));
    // v40: not 0 where the nearest depth is in another cell, v41 for the farthest.
    pixels.extend([vop2(LSHRREV, 40, k(24), 10), vop2(XOR, 40, v(8), 40)]);
    pixels.extend(byte(41, 16));
    pixels.extend([vop2(XOR, 41, v(11), 41), vop2(OR, 40, v(41), 40), vop2(AND, 40, 94, 40)]);
    pixels.extend(byte(41, 8));
    pixels.extend([
        vop2(XOR, 41, v(8), 41),
        vop2(AND, 42, LIT, 10),
        0xFF,
        vop2(XOR, 42, v(11), 42),
        vop2(OR, 41, v(42), 41),
        vop2(AND, 41, 94, 41),
        vop2(AND, 42, 95, 10),
    ]);
    pixels.extend(pick(10, v(10), v(42), 96));
    pixels.extend(pick(40, k(0), v(40), 96));
    pixels.extend(pick(41, k(0), v(41), 96));
    pixels.extend([0x4A0E_14F9, 0x0206_060B]);
    let mut far = vec![0xD501_000E, 0x01A9_0280];
    for (far_from, other) in [(13, 40), (14, 41)] {
        far.extend([vop3(CMP_NE_U32, 98), of(k(0), v(other), 0)]);
        far.extend(pick(far_from, v(far_from), k(0), 98));
    }
    vec![
        Edit { at: 0x2f8, has: &[0xF000_1108, 0x0002_0A00], put: texel },
        Edit { at: 0x324, has: &[0x4A0E_14F9, 0x0206_060B], put: pixels },
        // The two depths, at the same texel.
        Edit { at: 0x5c0, has: &[0xF000_1108, 0x0006_0A00], put: vec![0xF000_1108, 0x0006_0A26] },
        Edit { at: 0x5dc, has: &[0xF000_1108, 0x0008_0B00], put: vec![0xF000_1108, 0x0008_0B26] },
        Edit { at: 0x66c, has: &[0xD501_000E, 0x01A9_0280], put: far },
    ]
}

/// v16: the depth of the light, v17: one over its distance. s14, s18, s22 are what the view has for the depth and s15, s19, s23 for the distance. v24 to
/// v26 are free. Nearer by a hundredth of the distance, 0.75 m at the most: see `corrections/steady_halos.rs`.
fn steady_halos() -> Vec<Edit> {
    let put = vec![
        0x0E20_0711,
        vop3(LONG + MUL, 24),
        of(14, 15, 0),
        vop3(FMA, 24),
        of(18, 19, v(24)),
        vop3(FMA, 24),
        of(22, 23, v(24)), // the part that every distance has alike
        vop2(MUL, 25, LIT, 17),
        0.75f32.to_bits(),
        vop2(MIN, 25, LIT, 25),
        0.01f32.to_bits(),
        vop2(SUB, 25, F1, 25),
        vop1(RCP, 25, v(25)),
        vop2(SUB, 26, v(16), 24),
        vop3(FMA, 16),
        of(v(26), v(25), v(24)),
        S_NOP, // (The tables behind the code stay on 16 bytes.)
    ];
    vec![Edit { at: 0x2b0, has: &[0x0E20_0711], put }]
}

/// v`to`: the side of a texel of the water's maps, from a cell's in s`side`, the cells in s`cells` and the texels in `texels`. The title's own bits where
/// there are as many of both. v`spare` and VCC are free. See `corrections/water_texel.rs`.
const fn texels_side(to: u32, side: u32, cells: u32, texels: u32, spare: u32) -> [u32; 8] {
    [
        vop1(CVT_F32_U32, to, cells),
        vop1(CVT_F32_U32, spare, texels),
        vop1(RCP, spare, v(spare)),
        vop2(MUL, to, side, to),
        vop2(MUL, to, v(spare), to),
        vop3(CMP_NE_U32, VCC),
        of(cells, texels, 0),
        vop2(CNDMASK, to, side, to),
    ]
}

/// s2, s3: the side of a cell on each axis, which the program loads at `at` with `load` and divides the flow between two texels by, in v10 and v9 from the
/// places `over` on. The cells are 8 bytes in front of it. s10: not 0 where the texels are not as many, and then s11 says how many they are. s6 to s9 and
/// v12 to v14 are free there. (What asks s2 behind it, for how the height is shaped, asks it still.)
fn water_speed(at: usize, load: &'static [u32], over: [usize; 2]) -> Vec<Edit> {
    let cells = [load[0] & !(0x7F << 6) | 6 << 6, load[1] - 8];
    let mut across = vec![s_cmp_eq_u32(10, k(0)), sop2(S_CSELECT_B32, 8, 6, 11), sop2(S_CSELECT_B32, 9, 7, 11)];
    across.extend(texels_side(12, 2, 6, 8, 14));
    across.extend(texels_side(13, 3, 7, 9, 14));
    across.push(vop1(RCP, 10, v(12)));
    vec![
        Edit { at, has: load, put: [&cells, load].concat() },
        Edit { at: over[0], has: &[0x7E14_5402], put: across },
        Edit { at: over[1], has: &[0x7E12_5403], put: vec![vop1(RCP, 9, v(13))] },
    ]
}

/// s32, s33: the cells, s34, s35: the side of one, in front of everything that is worked out from them; from there on the texels of the map in s16 to s23,
/// and the side of one of those. v0 to v8 and v10 on are free. (A map that is not there has no texels, and reads as 0 wherever it is asked. The other map, in
/// s8 to s15, has as many: one pass makes both. Asked for its size it would be the one that is read most, and the translation would give the two other
/// registers.)
fn water_height() -> Vec<Edit> {
    let mut put = vec![
        vop1(MOV, 0, k(0)),
        0xF038_0308, // image_get_resinfo v[10:11], v0, s[16:23]
        0x0004_0A00,
        WAIT_IMAGES,
    ];
    for (cells, side, texels) in [(32, 34, 10), (33, 35, 11)] {
        put.extend([vopc(CMP_NE_U32, k(0), texels), vop2(CNDMASK, texels, cells, texels)]);
        put.extend(texels_side(12, side, cells, v(texels), 13));
        put.extend([vop1(READFIRSTLANE, side, v(12)), vop1(READFIRSTLANE, cells, v(texels))]);
    }
    put.push(vop1(RCP, 0, 34));
    vec![Edit { at: 0xa4, has: &[0x7E00_5422], put }]
}

fn word(code: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*code.get(at..)?.first_chunk()?))
}

fn put_word(code: &mut [u8], at: usize, word: u32) -> Option<()> {
    *code.get_mut(at..)?.first_chunk_mut()? = word.to_le_bytes();
    Some(())
}

/// `code` with the `edits`, which rise, and every branch and address of its own code where it was. And how far a place has moved.
fn edited(code: &[u8], edits: &[Edit]) -> Option<(Vec<u8>, impl Fn(usize) -> usize + use<>)> {
    let mut at = 0;
    for e in edits {
        let has = e.has.iter().enumerate().all(|(n, &is)| word(code, e.at + 4 * n) == Some(is));
        if e.at < at || !has {
            return None;
        }
        at = e.at + 4 * e.has.len();
    }
    // (A place at an edit is where the new words begin.)
    let steps: Vec<(usize, isize)> = edits.iter().map(|e| (e.at, 4 * (e.put.len() as isize - e.has.len() as isize))).collect();
    let moved = move |place: usize| place.wrapping_add_signed(steps.iter().filter(|(at, _)| *at < place).map(|(_, by)| by).sum());

    let mut out = code.to_vec();
    let all = gfx10::decode(code).ok()?;
    for (n, i) in all.iter().enumerate() {
        let Some(name) = i.name() else { continue };
        // (`s_swappc_b64` calls what fetches the vertices, which is no code of this program and comes back behind the call.)
        if name == "s_branch" || name.starts_with("s_cbranch_") {
            let by = i64::from(*i.words.first()? as u16 as i16);
            let to = usize::try_from(i.offset as i64 + 4 + 4 * by).ok()?;
            let by = (moved(to) as i64 - moved(i.offset) as i64 - 4) / 4;
            put_word(&mut out, i.offset, i.words[0] & 0xFFFF_0000 | u32::from(i16::try_from(by).ok()? as u16))?;
        } else if name == "s_getpc_b64" {
            // Its only use here: the low half, with what is far behind added by the next instruction.
            let add = all.get(n + 1).filter(|a| a.name() == Some("s_add_u32") && a.words.len() == 2)?;
            let low = i.words[0] >> 16 & 0x7F;
            if add.words[0] != sop2(0, low, low, LIT) {
                return None;
            }
            let here = i.offset + 4;
            let to = here + usize::try_from(add.words[1]).ok().filter(|&by| here + by <= code.len())?;
            put_word(&mut out, add.offset + 4, (moved(to) - moved(i.offset) - 4) as u32)?;
        } else if ["s_call_b64", "s_subvector_loop_begin", "s_subvector_loop_end"].contains(&name) {
            return None;
        }
    }
    // (From the last to the first: a place before is where it was.)
    for e in edits.iter().rev() {
        out.splice(e.at..e.at + 4 * e.has.len(), e.put.iter().flat_map(|w| w.to_le_bytes()));
    }
    Some((out, moved))
}

// The layout of a container's native programs: `larp-shader`, `native.rs`.
const XDAT: usize = 0x18;
const NATIVE: u32 = 0x0D;
const BLOB_HEAD: usize = 0x18;
const PAYLOAD: usize = 0x10;
/// Where the records of the vertex, pixel, mesh and compute program are said to be.
const SLOTS: [(usize, Kind); 4] = [(0x28, Kind::Other), (0x30, Kind::Pixel), (0x48, Kind::Other), (0x60, Kind::Compute)];
const NO_RECORD: u64 = 0xDEAD_BEEF_DEAD_BEEF;
const RECORD_MEMORY: usize = 0x4C;
const RECORD_REGISTERS: usize = 0x50;
const STAGE: usize = 0x54;
const COMPUTE_RSRC2: usize = STAGE + 0x24;
const PIXEL_PATCHES: usize = STAGE + 0x14C;
const PATCH: usize = 4 + 100 * 4;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Pixel,
    Compute,
    Other,
}

fn long(data: &[u8], at: usize) -> Option<usize> {
    usize::try_from(u64::from_le_bytes(*data.get(at..)?.first_chunk()?)).ok()
}

fn put_long(data: &mut [u8], at: usize, is: usize) -> Option<()> {
    *data.get_mut(at..)?.first_chunk_mut()? = (is as u64).to_le_bytes();
    Some(())
}

/// The unpacked programs `fssm` with the repair in the one that has a PC form.
fn in_programs(mut fssm: Vec<u8>, repair: &Repair) -> Option<Vec<u8>> {
    let (head, kind) = SLOTS.into_iter().find_map(|(at, kind)| {
        let record = u64::from_le_bytes(*fssm.get(PAYLOAD + at..)?.first_chunk()?);
        (record != NO_RECORD).then_some((PAYLOAD + usize::try_from(record).ok()?, kind))
    })?;
    let (at, size) = (PAYLOAD + long(&fssm, head)?, long(&fssm, head + 8)?);
    let (code, moved) = edited(fssm.get(at..at.checked_add(size)?)?, &(repair.edits)())?;

    // The new code behind all else; the old one is nobody's then.
    fssm.resize(fssm.len().next_multiple_of(256) + PAYLOAD, 0);
    let to = fssm.len() - PAYLOAD;
    fssm.extend(&code);
    put_long(&mut fssm, head, to)?;
    put_long(&mut fssm, head + 8, code.len())?;
    let all = fssm.len() - PAYLOAD;
    put_long(&mut fssm, 8, all)?;

    if repair.vgprs != 0 {
        let registers = word(&fssm, head + RECORD_REGISTERS)?;
        if registers & 0x3FF >= repair.vgprs {
            return None;
        }
        put_word(&mut fssm, head + RECORD_REGISTERS, registers & !0x3FF | repair.vgprs)?;
    }
    if repair.memory != 0 {
        if kind != Kind::Compute {
            return None;
        }
        let bytes = word(&fssm, head + RECORD_MEMORY)?;
        put_word(&mut fssm, head + RECORD_MEMORY, bytes + repair.memory)?;
        // In blocks of 512 bytes, in nine bits.
        let rsrc2 = word(&fssm, head + COMPUTE_RSRC2)?;
        let blocks = (rsrc2 >> 15 & 0x1FF) + repair.memory.div_ceil(512);
        if blocks * 512 > 32 * 1024 {
            return None;
        }
        put_word(&mut fssm, head + COMPUTE_RSRC2, rsrc2 & !(0x1FF << 15) | blocks << 15)?;
    }
    if kind == Kind::Pixel {
        for target in 0..8 {
            let at = head + PIXEL_PATCHES + target * PATCH;
            let export = word(&fssm, at)?;
            if export != u32::MAX {
                put_word(&mut fssm, at, u32::try_from(moved(4 * export as usize) / 4).ok()?)?;
            }
        }
    }
    Some(fssm)
}

/// A zlib stream of `data` as it is.
fn stored(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0x78, 0x01];
    let count = data.chunks(0xFFFF).count();
    for (n, block) in data.chunks(0xFFFF).enumerate() {
        out.push(u8::from(n + 1 == count));
        let size = block.len() as u16;
        out.extend(size.to_le_bytes().into_iter().chain((!size).to_le_bytes()));
        out.extend(block);
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in data {
        a = (a + u32::from(byte)) % 65521;
        b = (b + a) % 65521;
    }
    out.extend((b << 16 | a).to_be_bytes());
    out
}

fn unpacked(blob: &[u8]) -> Option<Vec<u8>> {
    let (packed, size) = (long(blob, 8)?, long(blob, 16).filter(|&size| size <= 16 << 20)?);
    let stream = blob.get(BLOB_HEAD..BLOB_HEAD.checked_add(packed)?)?;
    let mut out = vec![0; size];
    let mut state = zlib_rs::Inflate::new(true, 15);
    let end = state.decompress(stream, &mut out, zlib_rs::InflateFlush::Finish).ok()?;
    (end == zlib_rs::Status::StreamEnd && state.total_out() as usize == size).then_some(out)
}

/// The `DXIL` part of a console's container with the repair.
fn in_part(part: &[u8], repair: &Repair) -> Option<Vec<u8>> {
    let count = word(part, XDAT + 4)? as usize;
    let row = (0..count.min(64)).map(|n| XDAT + 12 + 12 * n).find(|&row| word(part, row) == Some(NATIVE))?;
    let (at, size) = (word(part, row + 4)? as usize, word(part, row + 8)? as usize);
    let blob = part.get(at..at.checked_add(size)?)?;
    let programs = in_programs(unpacked(blob)?, repair)?;
    let stream = stored(&programs);
    let mut out = part.to_vec();
    out.resize(out.len().next_multiple_of(4), 0);
    let to = out.len();
    out.extend(&blob[..8]);
    out.extend((stream.len() as u64).to_le_bytes().into_iter().chain((programs.len() as u64).to_le_bytes()));
    out.extend(&stream);
    put_word(&mut out, row + 4, u32::try_from(to).ok()?)?;
    put_word(&mut out, row + 8, u32::try_from(BLOB_HEAD + stream.len()).ok()?)?;
    out.resize(out.len().next_multiple_of(4), 0);
    Some(out)
}

/// `container` with the repair. The digest it carries stays: that is the name of the game's program.
fn in_container(container: &[u8], repair: &Repair) -> Option<Vec<u8>> {
    let c = larp_shader::Container::parse(container).ok()?;
    let first = 32 + 4 * c.parts.len();
    let mut out = container.get(..first)?.to_vec();
    let mut done = false;
    for (n, part) in c.parts.iter().enumerate() {
        let data = if part.fourcc == FourCC::DXIL { done = true; Cow::Owned(in_part(part.data, repair)?) } else { Cow::Borrowed(part.data) };
        let at = u32::try_from(out.len()).ok()?;
        put_word(&mut out, 32 + 4 * n, at)?;
        out.extend(container.get(part.offset..part.offset + 4)?);
        out.extend(u32::try_from(data.len()).ok()?.to_le_bytes());
        out.extend(&*data);
    }
    let size = u32::try_from(out.len()).ok()?;
    put_word(&mut out, 24, size)?;
    done.then_some(out)
}

fn rules(asked: Asked) -> impl Iterator<Item = &'static Repair> {
    REPAIRS.iter().filter(move |r| asked.has(r.row))
}

fn hash_of(repair: &Repair) -> u64 {
    u64::from_be_bytes(*repair.container.first_chunk().expect("thirty-two are more"))
}

/// The container of program `hash` to translate in the place of `container`, if a repair of it is asked for.
pub(crate) fn repaired(hash: u64, container: &[u8]) -> Option<Vec<u8>> {
    repaired_as(Asked::of_environment(), hash, container)
}

pub(crate) fn repaired_as(asked: Asked, hash: u64, container: &[u8]) -> Option<Vec<u8>> {
    let repair = rules(asked).find(|r| hash_of(r) == hash)?;
    if *blake3::hash(container).as_bytes() != repair.container {
        return None;
    }
    let new = in_container(container, repair);
    if new.is_none() {
        eprintln!("{hash:016x}: {} does not fit, the program stays as the game has it", repair.row);
    }
    new
}

/// A line for each program that is repaired: a pack from before is made again for these alone, and so it is when one is turned off.
pub(crate) fn recipe(out: &mut String) {
    append(out, Asked::of_environment());
}

fn append(out: &mut String, asked: Asked) {
    let version = blake3::hash(include_bytes!("repairs.rs")).to_hex();
    for repair in rules(asked) {
        out.push_str(&format!("\n{:016x} repair {}", hash_of(repair), &version[..16]));
    }
}

#[cfg(test)]
#[path = "repairs_tests.rs"]
mod tests;
