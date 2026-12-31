//! Pictures of ours, and not the Settings' icon, on the pause menu's copied rows: a trophy on Achievements, a power sign on Exit Game. (Darner's
//! `achievements/pause/trophy.rs`, GPL-3.0-or-later; the trophy is Meritline's, MIT.)
//!
//! The row's two icons (as it is, and chosen) name a picture by a dictionary (+0x188) and a key in it (+0x190). Once for each picture, on the menu's thread, two
//! textures of 64 x 64 are made by the engine's own function for that, with their texels, as it does itself at 0x2258D41; they go into a
//! dictionary of its class, registered under a name of ours in a free place of its store; then the copy's icons, before the copy is set up, are
//! pointed there. What the game has is only read.
//!
//! Whatever is not as expected leaves the Settings' icon, and that picture is not tried again in this run. `LARP_ACH_TROPHY=0`: no trophy.

use std::sync::OnceLock;
use std::sync::atomic::AtomicBool;

use super::{O, executable, half, in_image, ptr, read, replace_u32, replace_word, word};

/// The icon widget class, the normal icon's node id, the stock dictionary's
/// name, and the Settings row's normal and selected keys in it.
const ICON_CLASS: usize = super::ICON;
const ICON_NODE_ID: u32 = 0x4C95_0F98;
const ICON_BANK: usize = 0xF12C_8D5E_71C5_119B;
const SETTINGS_KEY: u32 = 0xEEEF_2841;
const SETTINGS_FOCUS_KEY: u32 = 0xB832_F9A3;
/// Our two keys (not among the stock ones).
const NORMAL: u32 = 0xC43D_F7B1;
const FOCUS: u32 = 0x508E_4020;

/// The texture factory (a thunk), its body, the resource creation it uses,
/// the function that writes a view's record, the texture and view classes.
const FACTORY: usize = 0x0520_4E60;
const FACTORY_BODY: usize = 0x0034_BEB0;
const CREATE_RESOURCE: usize = 0x0193_DE10;
const VIEW_WRITE: usize = 0x0501_F530;
const TEXTURE_VT: usize = 0x061E_CDB0;
const VIEW_VT: usize = 0x061E_CDA0;
/// The 12 stock keys known as 64 x 64 pause icons.
const STOCK_ICONS: [u32; 12] = [
    0x2216_0851, 0x49F4_50F8, 0x4FAF_39EF, 0x5485_3F96, 0x803C_5B31, 0x93D0_2962, 0xB832_F9A3, 0xBC3F_3895, 0xC07F_5D37,
    0xEEEF_2841, 0xFB72_01DB, 0xFC40_FF6E,
];

/// The texture store (its manager), the dictionary class and functions.
const MANAGER: usize = 0x0AB4_2E88;
const STOCK_SLOT: usize = 86;
const SLOTS_MAX: usize = 9000;
const MASK: u32 = 0x3F_FFFF;
const ALLOC: usize = 0x04F9_7130;
const CTOR: usize = 0x01D5_A370;
const DICT_INSERT: usize = 0x05C0_61F0;
const ADD_REF: usize = 0x014A_67C0;
const REGISTER: usize = 0x01D5_A3E0;
const DICTIONARY_VT: usize = 0x0662_3780;

/// A row's picture: the dictionary it goes into, its two keys there (as the row is, and chosen) and the texels of each.
pub(super) struct Picture {
    name: &'static str,
    bank: usize,
    keys: [u32; 2],
    pixels: fn(bool) -> Option<&'static Pixels>,
    tried: AtomicBool,
    /// The registered dictionary, once made.
    ready: OnceLock<usize>,
}

static TROPHY: Picture = Picture {
    name: "trophy",
    bank: BANK,
    keys: [NORMAL, FOCUS],
    pixels: |chosen| pixels(if chosen { FOCUS_ALPHA } else { NORMAL_ALPHA }),
    tried: AtomicBool::new(false),
    ready: OnceLock::new(),
};

static POWER: Picture = Picture {
    name: "power sign",
    bank: POWER_BANK,
    keys: [POWER_NORMAL, POWER_FOCUS],
    pixels: |chosen| Some(power(if chosen { 7.5 } else { 5.0 })),
    tried: AtomicBool::new(false),
    ready: OnceLock::new(),
};

/// The picture the copy labelled `label` gets, if any.
pub(super) fn of(label: u32) -> Option<&'static Picture> {
    match label {
        super::ACH_LABEL if wanted() => Some(&TROPHY),
        super::EXIT_LABEL => Some(&POWER),
        _ => None,
    }
}

const REGISTER_CODE: &str = concat!(
    "41 57 41 56 56 57 55 53 48 83 EC 28 48 89 CF 48 8B 09 4C 89 C3 48 89 D6 31 D2 4D 89 CE 48 89 D8 ",
    "44 8B 91 98 00 00 00 4C 8B 81 90 00 00 00 49 F7 F2 41 8B 14 90 83 FA FF 74 2E 48 8B 81 80 00 00 ",
    "00 41 89 D0 49 C1 E0 04 4A 8D 14 00 4A 39 1C 00 74 0A 8B 52 0C 83 FA FF 75 E7 EB 0C 8B 42 08 F7 ",
    "D0 A9 FF FF 3F 00 75 1B 48 8B 01 FF 90 08 01 00 00 48 8B 0F 89 C5 48 8B 01 FF 90 00 01 00 00 39 ",
    "C5 75 13 C7 06 FF FF 3F 00 48 83 C4 28 5B 5D 5F 5E 41 5E 41 5F C3 4C 8B 3F 48 89 F2 45 31 C0 49 ",
    "89 D9 49 8B 07 4C 89 F9 FF 90 E0 00 00 00 8B 1E 4C 89 F9 89 DA E8 96 10 2E FE 4C 89 30 4C 8D 74 ",
    "24 24 41 89 D8 41 8B 4F 08 4C 89 F2 E8 FF 48 04 03 41 8B 0E E8 47 7B D3 03 48 8B 07 8B 16 41 B8 ",
    "02 00 00 00 8B 48 08 48 83 C4 28 5B 5D 5F 5E 41 5E 41 5F E9 C8 33 53 03 ",
);
const REGISTER_CALLER_CODE: &str = concat!(
    "49 8B 0E 4C 8D 74 24 24 49 89 D8 4D 89 F9 4C 89 F2 E8 1B BA 60 FF ",
);
const PROPERTY_CODE: &str = concat!(
    "48 8B 81 88 01 00 00 48 89 CE 4C 8B AC 24 90 00 00 00 4C 89 CF 4C 89 C3 48 89 02 8B 81 90 01 00 ",
    "00 41 89 00 ",
);

/// The stock icon dictionary's 46 keys, in order (build 1.0.2.1).
const STOCK_KEYS: [u32; 46] = [
    0x001A_BBC6, 0x03BF_F049, 0x053D_E168, 0x0BC8_0642, 0x10C0_033A, 0x117A_36C3, 0x11C2_5A2E,
    0x2216_0851, 0x2C8E_10B9, 0x3B40_CE78, 0x3C68_7A77, 0x41C0_387A, 0x45DD_8379, 0x48B4_077D,
    0x49F4_50F8, 0x4FAF_39EF, 0x5485_3F96, 0x5A65_46C7, 0x6812_6DB2, 0x787E_343E, 0x803C_5B31,
    0x8385_C9BC, 0x860B_8449, 0x8803_478E, 0x8887_ADAB, 0x8B6B_FA01, 0x8C4E_3FDB, 0x8DD8_D599,
    0x93B0_91DA, 0x93D0_2962, 0x98C3_547B, 0xA38F_20C4, 0xA591_B0C6, 0xB4ED_DE05, 0xB832_F9A3,
    0xBC3F_3895, 0xBD1D_2485, 0xC07F_5D37, 0xC4C6_934F, 0xC51C_EFEA, 0xCD3F_6D74, 0xD95D_2C18,
    0xE98B_03CC, 0xEEEF_2841, 0xFB72_01DB, 0xFC40_FF6E
];

/// The trophy's alpha, 64 x 64 white (outline, and filled for the selected row), as
/// run-length `(count, alpha)` pairs.
const NORMAL_ALPHA: &[u8] = &[
    208, 0, 33, 1, 64, 0, 1, 3, 28, 0, 1, 1, 1, 2, 1, 16, 31, 17, 1, 7, 1, 0, 1, 1, 28, 0, 1, 12, 1,
    222, 1, 238, 1, 237, 27, 238, 1, 237, 1, 236, 1, 223, 1, 93, 1, 0, 1, 2, 25, 0, 1, 4, 1, 17, 1,
    33, 1, 243, 32, 255, 1, 247, 1, 23, 1, 0, 1, 1, 22, 0, 1, 2, 1, 0, 1, 36, 1, 238, 1, 239, 1,
    252, 1, 254, 28, 252, 2, 254, 1, 251, 1, 255, 1, 67, 1, 0, 1, 3, 22, 0, 1, 2, 1, 0, 1, 40, 2,
    255, 1, 254, 31, 255, 1, 253, 1, 254, 1, 66, 1, 0, 1, 3, 17, 0, 1, 1, 4, 2, 1, 4, 1, 2, 1, 41,
    2, 254, 2, 255, 1, 95, 1, 66, 1, 67, 22, 66, 1, 67, 1, 66, 1, 78, 1, 242, 1, 255, 1, 252, 1,
    255, 1, 67, 1, 1, 1, 4, 5, 1, 11, 0, 1, 3, 7, 0, 1, 31, 4, 255, 1, 27, 26, 0, 1, 4, 1, 237, 1,
    255, 1, 252, 1, 255, 1, 63, 7, 0, 1, 3, 9, 0, 1, 1, 1, 0, 1, 16, 4, 39, 1, 41, 1, 39, 1, 72, 4,
    255, 1, 42, 1, 3, 1, 5, 22, 3, 1, 4, 1, 3, 1, 20, 1, 238, 1, 255, 1, 252, 1, 255, 1, 79, 1, 17,
    1, 20, 4, 17, 1, 13, 9, 0, 1, 2, 1, 0, 1, 117, 1, 232, 1, 252, 1, 254, 6, 255, 1, 254, 2, 255,
    1, 37, 1, 0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 15, 1, 236, 1, 255, 1, 254, 1, 255, 1, 242, 4, 238, 1,
    237, 1, 236, 1, 232, 1, 140, 2, 1, 5, 0, 1, 2, 1, 0, 1, 42, 11, 255, 1, 254, 1, 255, 1, 54, 1,
    0, 1, 3, 22, 0, 1, 2, 1, 0, 1, 29, 1, 248, 1, 255, 1, 254, 10, 255, 1, 71, 1, 0, 1, 3, 4, 0, 1,
    3, 1, 0, 1, 69, 1, 254, 1, 251, 9, 255, 1, 254, 1, 255, 1, 58, 1, 0, 1, 3, 22, 0, 1, 2, 1, 0, 1,
    32, 1, 250, 1, 255, 1, 254, 1, 255, 5, 252, 1, 253, 1, 254, 1, 249, 1, 252, 1, 129, 1, 0, 1, 4,
    4, 0, 1, 3, 1, 0, 1, 65, 1, 255, 1, 253, 8, 255, 1, 254, 2, 255, 1, 37, 1, 0, 1, 2, 22, 0, 1, 1,
    1, 0, 1, 15, 1, 237, 1, 255, 1, 254, 8, 255, 1, 251, 1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1,
    0, 1, 66, 1, 255, 1, 252, 1, 255, 1, 241, 1, 54, 1, 39, 1, 42, 1, 39, 1, 72, 4, 255, 1, 39, 1,
    0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1, 253, 1, 255, 1, 115, 1, 66, 1, 68, 1, 67,
    1, 66, 1, 206, 1, 255, 1, 249, 1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1, 0, 1, 66, 1, 255, 1,
    252, 1, 255, 1, 237, 1, 9, 3, 0, 1, 31, 4, 255, 1, 39, 1, 0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 17, 1,
    238, 1, 255, 1, 252, 1, 255, 1, 56, 4, 0, 1, 185, 1, 255, 1, 248, 1, 255, 1, 127, 1, 0, 1, 4, 4,
    0, 1, 3, 1, 0, 1, 66, 1, 255, 1, 252, 1, 255, 1, 238, 1, 19, 1, 2, 1, 5, 1, 2, 1, 41, 4, 255, 1,
    39, 1, 0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1, 252, 1, 255, 1, 68, 1, 3, 1, 6, 1,
    5, 1, 3, 1, 190, 1, 255, 1, 248, 1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1, 0, 1, 67, 1, 255, 1,
    252, 1, 255, 1, 237, 1, 16, 1, 0, 1, 3, 1, 0, 1, 39, 4, 255, 1, 39, 1, 0, 1, 2, 22, 0, 1, 1, 1,
    0, 1, 17, 1, 238, 1, 255, 1, 252, 1, 255, 1, 66, 1, 0, 1, 3, 1, 2, 1, 0, 1, 187, 1, 255, 1, 248,
    1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1, 0, 1, 59, 1, 255, 1, 253, 1, 255, 1, 247, 1, 29, 1,
    0, 1, 4, 1, 0, 1, 39, 4, 255, 1, 39, 1, 0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1,
    252, 1, 255, 1, 66, 1, 0, 1, 4, 1, 1, 1, 0, 1, 206, 1, 255, 1, 249, 1, 255, 1, 116, 1, 0, 1, 4,
    4, 0, 1, 2, 1, 0, 1, 39, 4, 255, 1, 39, 1, 0, 1, 4, 1, 0, 1, 39, 4, 255, 1, 39, 1, 0, 1, 2, 22,
    0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1, 252, 1, 255, 1, 66, 1, 0, 1, 4, 2, 0, 1, 217, 1, 255,
    1, 249, 1, 255, 1, 95, 1, 0, 1, 4, 4, 0, 1, 2, 1, 0, 1, 32, 1, 250, 1, 255, 1, 252, 1, 255, 1,
    65, 1, 0, 1, 5, 1, 0, 1, 39, 4, 255, 1, 38, 1, 0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 16, 1, 237, 1,
    255, 1, 252, 1, 255, 1, 66, 1, 0, 1, 4, 1, 0, 1, 18, 1, 237, 1, 255, 1, 251, 1, 254, 1, 82, 1,
    0, 1, 4, 4, 0, 1, 1, 1, 0, 1, 7, 1, 227, 1, 255, 1, 250, 1, 255, 1, 97, 1, 1, 1, 6, 1, 0, 1, 36,
    1, 253, 1, 255, 1, 254, 1, 255, 1, 46, 1, 0, 1, 2, 22, 0, 1, 1, 1, 0, 1, 23, 1, 242, 1, 255, 1,
    252, 1, 255, 1, 62, 1, 0, 1, 5, 1, 1, 1, 43, 1, 255, 2, 254, 1, 255, 1, 51, 1, 0, 1, 2, 5, 0, 1,
    2, 1, 0, 1, 193, 1, 255, 1, 248, 1, 255, 1, 161, 1, 0, 1, 4, 1, 0, 1, 22, 1, 242, 1, 255, 1,
    252, 1, 255, 1, 67, 1, 0, 1, 3, 22, 0, 1, 2, 1, 0, 1, 40, 4, 255, 1, 44, 1, 0, 1, 6, 1, 0, 1,
    97, 1, 255, 1, 250, 1, 255, 1, 233, 1, 16, 1, 0, 1, 1, 5, 0, 1, 4, 1, 0, 1, 126, 1, 255, 1, 250,
    1, 254, 1, 242, 1, 31, 2, 2, 1, 6, 1, 226, 1, 255, 1, 250, 1, 255, 1, 104, 1, 0, 1, 4, 22, 0, 1,
    3, 1, 0, 1, 74, 1, 255, 1, 252, 1, 255, 1, 246, 1, 25, 1, 0, 1, 4, 1, 10, 1, 217, 1, 255, 1,
    250, 1, 254, 1, 186, 1, 0, 1, 2, 6, 0, 1, 2, 1, 0, 1, 39, 1, 248, 1, 253, 1, 251, 1, 255, 1,
    176, 1, 0, 1, 5, 1, 0, 1, 200, 1, 255, 1, 249, 1, 255, 1, 163, 1, 1, 1, 4, 22, 0, 1, 4, 1, 1, 1,
    132, 1, 255, 1, 249, 1, 255, 1, 225, 1, 8, 1, 4, 1, 0, 1, 131, 1, 255, 2, 252, 1, 255, 1, 91, 1,
    0, 1, 4, 7, 0, 1, 3, 1, 0, 1, 168, 1, 255, 1, 251, 1, 252, 1, 255, 1, 94, 2, 0, 1, 155, 1, 255,
    1, 249, 1, 255, 1, 211, 2, 0, 1, 1, 21, 0, 1, 2, 1, 0, 1, 182, 1, 255, 1, 248, 1, 255, 1, 185,
    2, 0, 1, 68, 1, 248, 1, 252, 1, 251, 1, 254, 1, 214, 1, 0, 2, 1, 7, 0, 1, 2, 1, 1, 1, 44, 1,
    253, 1, 252, 1, 253, 1, 252, 1, 255, 1, 141, 1, 0, 1, 57, 1, 255, 1, 252, 1, 254, 1, 248, 1, 38,
    2, 2, 20, 0, 1, 1, 1, 2, 1, 17, 1, 235, 1, 255, 1, 250, 1, 255, 1, 89, 1, 0, 1, 125, 1, 252, 2,
    254, 1, 250, 1, 255, 1, 80, 1, 0, 1, 3, 9, 0, 1, 3, 1, 0, 1, 123, 1, 255, 1, 250, 2, 254, 1,
    255, 1, 197, 1, 115, 1, 240, 1, 255, 1, 250, 1, 255, 1, 135, 1, 0, 1, 6, 20, 0, 1, 6, 1, 0, 1,
    102, 1, 255, 1, 251, 1, 255, 1, 249, 1, 142, 1, 204, 2, 255, 1, 254, 1, 250, 1, 255, 1, 150, 1,
    0, 1, 3, 11, 0, 1, 4, 1, 0, 1, 141, 1, 255, 1, 253, 2, 252, 2, 255, 1, 254, 1, 255, 2, 254, 1,
    240, 1, 49, 1, 0, 1, 2, 18, 0, 1, 2, 1, 0, 1, 31, 1, 223, 1, 254, 1, 253, 4, 255, 2, 252, 1,
    253, 1, 255, 1, 166, 1, 0, 1, 3, 1, 1, 11, 0, 1, 1, 1, 3, 1, 0, 1, 113, 1, 252, 1, 255, 1, 252,
    1, 250, 1, 251, 3, 255, 1, 254, 1, 255, 1, 249, 1, 130, 1, 0, 1, 2, 16, 0, 1, 2, 1, 0, 1, 104,
    1, 241, 1, 255, 1, 254, 3, 255, 1, 251, 1, 249, 1, 252, 2, 255, 1, 128, 1, 0, 1, 2, 1, 1, 14, 0,
    1, 3, 1, 0, 1, 57, 1, 197, 3, 255, 1, 253, 1, 251, 1, 253, 1, 255, 1, 253, 2, 255, 1, 43, 2, 2,
    14, 0, 1, 1, 1, 2, 1, 22, 1, 250, 1, 255, 1, 252, 1, 255, 1, 253, 1, 251, 1, 253, 3, 255, 1,
    199, 1, 61, 1, 0, 2, 1, 16, 0, 1, 3, 2, 0, 1, 86, 1, 186, 1, 242, 3, 255, 1, 253, 1, 255, 1,
    251, 1, 254, 1, 80, 1, 0, 1, 6, 14, 0, 1, 5, 1, 0, 1, 49, 1, 255, 1, 253, 1, 255, 1, 253, 3,
    255, 1, 232, 1, 175, 1, 78, 2, 0, 1, 3, 19, 0, 1, 2, 3, 0, 1, 26, 1, 79, 1, 142, 1, 213, 1, 255,
    1, 252, 1, 254, 1, 253, 1, 225, 1, 43, 1, 0, 1, 5, 12, 0, 1, 5, 1, 0, 1, 25, 1, 209, 2, 253, 1,
    252, 1, 255, 1, 211, 1, 139, 1, 83, 1, 16, 3, 0, 1, 2, 22, 0, 1, 3, 1, 2, 3, 0, 1, 5, 1, 175, 1,
    255, 1, 251, 1, 254, 1, 255, 1, 230, 1, 59, 1, 0, 1, 1, 1, 2, 8, 0, 2, 2, 1, 0, 1, 42, 1, 212,
    1, 255, 1, 253, 1, 251, 1, 255, 1, 202, 1, 9, 3, 0, 2, 3, 26, 0, 1, 1, 1, 3, 1, 5, 1, 0, 1, 9,
    1, 191, 1, 255, 1, 251, 1, 253, 1, 255, 1, 251, 1, 121, 1, 3, 1, 0, 1, 4, 1, 3, 4, 0, 1, 2, 1,
    4, 2, 0, 1, 101, 1, 242, 1, 255, 1, 252, 1, 251, 1, 255, 1, 212, 1, 23, 1, 0, 1, 6, 1, 3, 1, 1,
    31, 0, 1, 2, 1, 0, 1, 10, 1, 191, 1, 255, 1, 250, 1, 253, 2, 255, 1, 201, 1, 50, 2, 0, 1, 1, 2,
    3, 1, 2, 2, 0, 1, 35, 1, 185, 2, 255, 1, 253, 1, 250, 1, 255, 1, 213, 1, 24, 1, 0, 1, 2, 35, 0,
    1, 2, 1, 0, 1, 10, 1, 182, 1, 255, 1, 253, 2, 252, 1, 255, 1, 250, 1, 166, 1, 72, 4, 0, 1, 60,
    1, 154, 1, 242, 1, 255, 3, 252, 1, 255, 1, 203, 1, 24, 1, 0, 1, 3, 37, 0, 1, 2, 1, 0, 1, 1, 1,
    138, 2, 255, 1, 251, 1, 252, 3, 255, 1, 195, 1, 99, 1, 88, 1, 184, 3, 255, 1, 252, 1, 251, 2,
    255, 1, 159, 1, 11, 1, 0, 1, 2, 39, 0, 2, 1, 1, 0, 1, 71, 1, 206, 2, 255, 1, 251, 1, 250, 1,
    253, 4, 255, 1, 254, 2, 250, 2, 255, 1, 220, 1, 87, 2, 0, 1, 2, 42, 0, 1, 4, 1, 0, 1, 8, 1, 133,
    1, 233, 2, 255, 6, 252, 2, 255, 1, 241, 1, 150, 1, 19, 1, 0, 1, 3, 1, 1, 44, 0, 1, 3, 2, 0, 1,
    23, 1, 115, 1, 211, 4, 255, 1, 254, 1, 255, 1, 222, 1, 127, 1, 33, 2, 0, 1, 3, 47, 0, 1, 1, 1,
    3, 2, 0, 1, 5, 1, 93, 1, 246, 1, 254, 1, 252, 1, 254, 1, 128, 1, 13, 2, 0, 1, 3, 1, 1, 50, 0, 1,
    1, 1, 5, 1, 0, 1, 3, 1, 237, 1, 255, 1, 252, 1, 255, 1, 55, 1, 0, 1, 7, 1, 2, 53, 0, 2, 1, 1,
    20, 1, 238, 1, 255, 1, 252, 1, 255, 1, 69, 1, 1, 1, 3, 54, 0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255,
    1, 252, 1, 255, 1, 66, 1, 0, 1, 3, 54, 0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1, 252, 1, 255, 1,
    66, 1, 0, 1, 3, 54, 0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1, 252, 1, 255, 1, 66, 1, 0, 1, 3, 54,
    0, 1, 1, 1, 0, 1, 17, 1, 238, 1, 255, 1, 252, 1, 255, 1, 66, 1, 0, 1, 3, 48, 0, 1, 1, 1, 2, 4,
    1, 1, 2, 1, 1, 1, 18, 1, 238, 1, 255, 1, 252, 1, 255, 1, 67, 1, 1, 1, 4, 4, 1, 2, 2, 41, 0, 1,
    2, 8, 0, 1, 12, 1, 237, 1, 255, 1, 252, 1, 255, 1, 63, 8, 0, 1, 2, 39, 0, 1, 1, 1, 0, 1, 25, 1,
    33, 1, 17, 1, 18, 2, 17, 1, 19, 1, 17, 1, 43, 1, 246, 1, 255, 1, 252, 1, 255, 1, 79, 1, 17, 1,
    20, 2, 17, 1, 18, 1, 17, 2, 30, 1, 0, 1, 1, 37, 0, 1, 2, 1, 0, 1, 104, 1, 240, 1, 247, 1, 237,
    5, 238, 1, 242, 4, 255, 1, 242, 6, 238, 1, 245, 1, 246, 1, 129, 1, 0, 1, 2, 35, 0, 1, 2, 1, 0,
    1, 26, 1, 250, 23, 255, 1, 48, 1, 0, 1, 2, 34, 0, 1, 2, 1, 0, 1, 31, 1, 255, 1, 254, 1, 251, 7,
    252, 4, 253, 9, 252, 1, 255, 1, 56, 1, 0, 1, 3, 35, 0, 1, 2, 1, 0, 1, 129, 1, 254, 21, 255, 1,
    156, 1, 0, 1, 2, 37, 0, 1, 1, 1, 0, 1, 46, 1, 66, 1, 65, 16, 66, 1, 65, 1, 66, 1, 52, 2, 0, 1,
    1, 38, 0, 1, 2, 22, 0, 1, 1, 41, 0, 1, 2, 21, 3, 213, 0
];
const FOCUS_ALPHA: &[u8] = &[
    255, 0, 17, 0, 32, 2, 1, 1, 64, 0, 1, 1, 30, 0, 1, 36, 29, 39, 1, 38, 1, 39, 1, 15, 1, 0, 1, 1,
    26, 0, 1, 1, 1, 3, 1, 33, 1, 239, 2, 254, 27, 255, 1, 253, 1, 254, 1, 220, 1, 21, 2, 1, 24, 0,
    1, 2, 1, 0, 1, 36, 1, 239, 1, 254, 30, 255, 1, 254, 1, 255, 1, 67, 1, 0, 1, 3, 24, 0, 1, 2, 1,
    0, 1, 40, 2, 255, 1, 253, 1, 255, 28, 254, 1, 252, 1, 253, 1, 66, 1, 0, 1, 3, 18, 0, 1, 1, 5, 2,
    1, 4, 1, 2, 1, 41, 1, 254, 1, 255, 1, 254, 29, 255, 1, 253, 1, 255, 1, 67, 1, 1, 1, 4, 6, 1, 11,
    0, 1, 3, 8, 0, 1, 31, 2, 255, 1, 254, 29, 255, 1, 253, 1, 255, 1, 63, 8, 0, 1, 3, 9, 0, 1, 1, 1,
    0, 1, 16, 5, 39, 1, 41, 1, 39, 1, 72, 2, 255, 1, 254, 29, 255, 1, 253, 1, 255, 1, 79, 1, 17, 1,
    20, 5, 17, 1, 13, 9, 0, 1, 2, 1, 0, 1, 117, 1, 232, 1, 252, 1, 254, 40, 255, 1, 242, 5, 238, 1,
    237, 1, 236, 1, 232, 1, 140, 2, 1, 5, 0, 1, 2, 1, 0, 1, 42, 54, 255, 1, 71, 1, 0, 1, 3, 4, 0, 1,
    3, 1, 0, 1, 69, 1, 254, 1, 251, 42, 255, 6, 252, 1, 253, 1, 254, 1, 249, 1, 252, 1, 129, 1, 0,
    1, 4, 4, 0, 1, 3, 1, 0, 1, 65, 1, 255, 1, 253, 50, 255, 1, 251, 1, 255, 1, 127, 1, 0, 1, 4, 4,
    0, 1, 3, 1, 0, 1, 66, 1, 255, 1, 252, 1, 255, 1, 241, 1, 54, 1, 39, 1, 40, 1, 41, 1, 39, 1, 72,
    2, 255, 1, 254, 29, 255, 1, 254, 1, 255, 1, 115, 1, 66, 1, 68, 1, 66, 1, 67, 1, 66, 1, 206, 1,
    255, 1, 249, 1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1, 0, 1, 66, 1, 255, 1, 252, 1, 255, 1,
    237, 1, 9, 4, 0, 1, 31, 2, 255, 1, 254, 29, 255, 1, 253, 1, 255, 1, 56, 5, 0, 1, 185, 1, 255, 1,
    248, 1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1, 0, 1, 66, 1, 255, 1, 252, 1, 255, 1, 238, 1, 19,
    1, 2, 1, 3, 1, 4, 1, 2, 1, 41, 2, 255, 1, 254, 29, 255, 1, 253, 1, 255, 1, 68, 1, 3, 1, 6, 1, 3,
    1, 5, 1, 3, 1, 190, 1, 255, 1, 248, 1, 255, 1, 127, 1, 0, 1, 4, 4, 0, 1, 3, 1, 0, 1, 67, 1, 255,
    1, 252, 1, 255, 1, 237, 1, 16, 1, 0, 1, 1, 1, 2, 1, 0, 1, 39, 2, 255, 1, 254, 29, 255, 1, 253,
    1, 255, 1, 66, 1, 0, 1, 3, 1, 0, 1, 2, 1, 0, 1, 187, 1, 255, 1, 248, 1, 255, 1, 127, 1, 0, 1, 4,
    4, 0, 1, 3, 1, 0, 1, 59, 1, 255, 1, 253, 1, 255, 1, 247, 1, 29, 1, 0, 2, 2, 1, 0, 1, 39, 2, 255,
    1, 254, 29, 255, 1, 253, 1, 255, 1, 66, 1, 0, 1, 3, 2, 1, 1, 0, 1, 206, 1, 255, 1, 249, 1, 255,
    1, 116, 1, 0, 1, 4, 4, 0, 1, 2, 1, 0, 1, 39, 4, 255, 1, 39, 1, 0, 2, 2, 1, 0, 1, 39, 2, 255, 1,
    254, 29, 255, 1, 253, 1, 255, 1, 66, 1, 0, 1, 3, 1, 1, 2, 0, 1, 217, 1, 255, 1, 249, 1, 255, 1,
    95, 1, 0, 1, 4, 4, 0, 1, 2, 1, 0, 1, 32, 1, 250, 1, 255, 1, 252, 1, 255, 1, 65, 1, 0, 1, 3, 1,
    2, 1, 0, 1, 39, 2, 255, 1, 254, 29, 255, 1, 253, 1, 255, 1, 66, 1, 0, 1, 3, 1, 1, 1, 0, 1, 18,
    1, 237, 1, 255, 1, 251, 1, 254, 1, 82, 1, 0, 1, 4, 4, 0, 1, 1, 1, 0, 1, 7, 1, 227, 1, 255, 1,
    250, 1, 255, 1, 97, 1, 1, 1, 4, 1, 2, 1, 0, 1, 37, 1, 254, 1, 255, 1, 254, 29, 255, 1, 253, 1,
    255, 1, 64, 1, 0, 1, 3, 1, 2, 1, 1, 1, 43, 1, 255, 2, 254, 1, 255, 1, 51, 1, 0, 1, 2, 5, 0, 1,
    2, 1, 0, 1, 193, 1, 255, 1, 248, 1, 255, 1, 161, 1, 0, 1, 3, 1, 1, 1, 0, 1, 19, 1, 239, 1, 255,
    1, 254, 28, 255, 1, 254, 2, 255, 1, 41, 1, 0, 1, 2, 1, 4, 1, 0, 1, 97, 1, 255, 1, 250, 1, 255,
    1, 233, 1, 16, 1, 0, 1, 1, 5, 0, 1, 4, 1, 0, 1, 126, 1, 255, 1, 250, 1, 254, 1, 242, 1, 31, 1,
    1, 1, 3, 1, 0, 1, 4, 1, 224, 1, 255, 1, 253, 28, 255, 1, 254, 1, 255, 1, 244, 1, 23, 1, 0, 1, 2,
    1, 4, 1, 10, 1, 217, 1, 255, 1, 250, 1, 254, 1, 186, 1, 0, 1, 2, 6, 0, 1, 2, 1, 0, 1, 39, 1,
    248, 1, 253, 1, 251, 1, 255, 1, 176, 1, 0, 1, 5, 1, 2, 1, 0, 1, 196, 1, 255, 1, 252, 28, 255, 1,
    253, 1, 255, 1, 221, 1, 5, 1, 1, 1, 6, 1, 0, 1, 131, 1, 255, 2, 252, 1, 255, 1, 91, 1, 0, 1, 4,
    7, 0, 1, 3, 1, 0, 1, 168, 1, 255, 1, 251, 1, 252, 1, 255, 1, 94, 1, 0, 1, 6, 1, 4, 1, 142, 1,
    254, 1, 251, 28, 255, 1, 251, 1, 254, 1, 174, 1, 3, 1, 4, 1, 0, 1, 68, 1, 248, 1, 252, 1, 251,
    1, 254, 1, 214, 1, 0, 2, 1, 7, 0, 1, 2, 1, 1, 1, 44, 1, 253, 1, 252, 1, 253, 1, 252, 1, 255, 1,
    138, 1, 3, 1, 0, 1, 83, 1, 255, 1, 252, 28, 255, 1, 251, 1, 255, 1, 113, 1, 0, 1, 4, 1, 122, 1,
    252, 2, 254, 1, 250, 1, 255, 1, 80, 1, 0, 1, 3, 9, 0, 1, 3, 1, 0, 1, 123, 1, 255, 1, 250, 2,
    254, 1, 255, 1, 201, 1, 105, 1, 33, 1, 220, 1, 255, 1, 253, 26, 255, 2, 254, 1, 236, 1, 57, 1,
    112, 1, 209, 2, 255, 1, 254, 1, 250, 1, 255, 1, 150, 1, 0, 1, 3, 11, 0, 1, 4, 1, 0, 1, 141, 1,
    255, 1, 253, 2, 252, 2, 255, 1, 223, 1, 222, 1, 255, 1, 254, 26, 255, 1, 254, 1, 255, 1, 237, 1,
    232, 2, 255, 2, 252, 1, 253, 1, 255, 1, 166, 1, 0, 1, 3, 1, 1, 11, 0, 1, 1, 1, 3, 1, 0, 1, 113,
    1, 252, 1, 255, 1, 252, 1, 250, 1, 251, 34, 255, 2, 250, 1, 252, 2, 255, 1, 128, 1, 0, 1, 2, 1,
    1, 14, 0, 1, 3, 1, 0, 1, 57, 1, 197, 3, 255, 1, 251, 1, 250, 1, 253, 1, 254, 26, 255, 2, 253, 1,
    250, 1, 251, 3, 255, 1, 199, 1, 61, 1, 0, 2, 1, 16, 0, 1, 3, 2, 0, 1, 86, 1, 186, 1, 242, 4,
    255, 1, 253, 24, 255, 1, 253, 4, 255, 1, 232, 1, 175, 1, 78, 2, 0, 1, 3, 19, 0, 1, 2, 3, 0, 1,
    26, 1, 79, 1, 143, 1, 211, 1, 242, 1, 255, 2, 254, 21, 255, 1, 253, 1, 255, 1, 224, 1, 200, 1,
    140, 1, 83, 1, 16, 3, 0, 1, 2, 22, 0, 1, 3, 1, 2, 3, 0, 1, 5, 1, 23, 1, 118, 1, 255, 1, 252, 1,
    254, 19, 255, 1, 251, 1, 255, 1, 139, 1, 7, 4, 0, 2, 3, 26, 0, 1, 1, 1, 3, 1, 4, 3, 0, 1, 114,
    1, 255, 1, 250, 1, 253, 16, 255, 1, 254, 1, 250, 1, 255, 1, 141, 2, 0, 1, 1, 1, 4, 1, 3, 1, 1,
    31, 0, 1, 1, 1, 2, 1, 5, 1, 0, 1, 120, 2, 255, 1, 252, 14, 255, 1, 253, 1, 254, 1, 255, 1, 147,
    1, 0, 1, 4, 1, 1, 38, 0, 1, 4, 1, 0, 1, 102, 1, 237, 1, 255, 1, 251, 1, 254, 10, 255, 1, 254, 1,
    251, 1, 255, 1, 248, 1, 122, 1, 0, 1, 3, 1, 1, 40, 0, 1, 3, 1, 0, 1, 36, 1, 188, 2, 255, 1, 251,
    1, 253, 6, 255, 1, 253, 1, 251, 2, 255, 1, 205, 1, 52, 1, 0, 1, 2, 43, 0, 1, 4, 2, 0, 1, 117, 1,
    238, 10, 255, 1, 245, 1, 137, 1, 6, 1, 0, 1, 4, 45, 0, 1, 2, 1, 1, 1, 0, 1, 25, 1, 116, 1, 211,
    1, 255, 1, 254, 2, 255, 1, 254, 1, 255, 1, 222, 1, 128, 1, 35, 2, 0, 1, 3, 48, 0, 1, 3, 2, 0, 1,
    5, 1, 202, 1, 255, 1, 252, 1, 253, 1, 254, 1, 224, 1, 13, 2, 0, 1, 3, 1, 1, 50, 0, 1, 1, 1, 6,
    1, 0, 1, 186, 1, 255, 1, 252, 1, 253, 1, 255, 1, 214, 1, 0, 1, 4, 1, 3, 53, 0, 1, 2, 1, 1, 1,
    190, 1, 255, 1, 252, 1, 253, 1, 255, 1, 216, 1, 1, 1, 0, 1, 1, 53, 0, 1, 2, 1, 0, 1, 189, 1,
    255, 1, 252, 1, 253, 1, 255, 1, 216, 2, 0, 1, 1, 53, 0, 1, 2, 1, 0, 1, 189, 1, 255, 1, 252, 1,
    253, 1, 255, 1, 216, 2, 0, 1, 1, 53, 0, 1, 2, 1, 0, 1, 189, 1, 255, 1, 252, 1, 253, 1, 255, 1,
    216, 2, 0, 1, 1, 49, 0, 4, 1, 1, 3, 1, 1, 1, 189, 1, 255, 1, 252, 1, 253, 1, 255, 1, 216, 2, 1,
    1, 2, 3, 1, 45, 0, 1, 2, 6, 0, 1, 188, 1, 255, 1, 252, 1, 253, 1, 255, 1, 215, 6, 0, 1, 3, 43,
    0, 1, 1, 1, 0, 1, 3, 3, 17, 1, 19, 1, 17, 1, 193, 1, 255, 1, 252, 1, 253, 1, 255, 1, 219, 2, 17,
    1, 18, 2, 17, 1, 7, 1, 0, 1, 1, 41, 0, 1, 2, 1, 0, 1, 71, 1, 215, 1, 236, 1, 237, 3, 238, 1,
    251, 4, 255, 1, 252, 3, 238, 1, 237, 1, 236, 1, 223, 1, 93, 1, 0, 1, 2, 39, 0, 2, 1, 1, 6, 1,
    224, 18, 255, 1, 247, 1, 21, 1, 0, 1, 1, 38, 0, 1, 1, 1, 0, 1, 18, 1, 239, 2, 253, 4, 254, 6,
    255, 4, 254, 2, 253, 1, 255, 1, 41, 1, 0, 1, 2, 38, 0, 1, 1, 1, 0, 1, 18, 1, 238, 19, 254, 1,
    41, 1, 0, 1, 2, 38, 0, 2, 1, 1, 8, 1, 232, 1, 255, 1, 254, 14, 255, 1, 254, 1, 255, 1, 254, 1,
    25, 1, 0, 1, 1, 39, 0, 1, 3, 1, 0, 1, 93, 1, 237, 1, 252, 1, 254, 12, 255, 1, 254, 1, 252, 1,
    243, 1, 118, 1, 0, 1, 2, 41, 0, 1, 1, 1, 0, 1, 20, 16, 39, 1, 26, 1, 0, 1, 1, 43, 0, 1, 2, 18,
    0, 1, 2, 45, 0, 1, 1, 16, 2, 1, 1, 215, 0
];
/// Our dictionary's name: FNV-1a 64 of `darner_pause_achievements_trophy`.
const BANK: usize = 0xF8B0_5A26_B1BA_13D0;

/// The power sign's dictionary (FNV-1a 64 of `tequila_pause_exit_power`) and keys.
const POWER_BANK: usize = 0xBEAB_B567_0F94_B2FC;
const POWER_NORMAL: u32 = 0x7E51_0FF1;
const POWER_FOCUS: u32 = 0x7E51_0FF2;

/// Whether the trophy is wanted (`LARP_ACH_TROPHY=0`: the gear stays).
fn wanted() -> bool {
    std::env::var("LARP_ACH_TROPHY").map_or(true, |v| v.trim() != "0")
}

/// 64 x 64 RGBA8 pixels of white with `alpha` (run-length), kept for the run.
#[repr(C, align(64))]
struct Pixels([u8; 16384]);

fn pixels(alpha: &[u8]) -> Option<&'static Pixels> {
    let mut px = Box::new(Pixels([0; 16384]));
    let mut i = 0usize;
    for pair in alpha.chunks_exact(2) {
        for _ in 0..pair[0] {
            let at = px.0.get_mut(i * 4..i * 4 + 4)?;
            at.copy_from_slice(&[0xFF, 0xFF, 0xFF, pair[1]]);
            i += 1;
        }
    }
    (i == 4096).then(|| &*Box::leak(px))
}

/// A power sign, white: a ring open at the top and a bar through the gap, `thick` pixels wide with round ends.
fn power(thick: f32) -> &'static Pixels {
    const CENTRE: (f32, f32) = (32.0, 35.0);
    const RADIUS: f32 = 21.0;
    /// Where the bar starts and ends.
    const BAR: (f32, f32) = (9.0, 31.0);
    /// Half of the opening, from straight up.
    const GAP: f32 = 0.70;
    let half = thick / 2.0;
    let ends = [-GAP, GAP].map(|a: f32| (CENTRE.0 + RADIUS * a.sin(), CENTRE.1 - RADIUS * a.cos()));
    let inside = |x: f32, y: f32| {
        let (dx, dy) = (x - CENTRE.0, y - CENTRE.1);
        let ring = (dx.hypot(dy) - RADIUS).abs() <= half && dx.atan2(-dy).abs() >= GAP;
        ring || ends.iter().any(|e| (x - e.0).hypot(y - e.1) <= half) || (x - CENTRE.0).hypot(y - y.clamp(BAR.0, BAR.1)) <= half
    };
    let mut px = Box::new(Pixels([0; 16384]));
    for (i, texel) in px.0.chunks_exact_mut(4).enumerate() {
        let (x, y) = ((i % 64) as f32, (i / 64) as f32);
        // (4 x 4 samples a texel, for smooth edges.)
        let hits = (0..16).filter(|s| inside(x + ((s % 4) as f32 + 0.5) / 4.0, y + ((s / 4) as f32 + 0.5) / 4.0)).count();
        texel.copy_from_slice(&[0xFF, 0xFF, 0xFF, (hits * 255 / 16) as u8]);
    }
    Box::leak(px)
}

/// The engine's records of views, 32 bytes each, as the renderer writes them (`render::records`).
fn view_ok(view_base: usize, p: usize) -> bool {
    view_base >= 0x10000 && p >= view_base && (p - view_base) % 32 == 0 && word(p, 0) == Some(crate::render::records::TAG)
}

/// The stock dictionary as 1.0.2.1 has it: its 46 keys in order, its textures,
/// and the 12 pause icons 64 x 64 with views of their own.
#[derive(PartialEq, Eq)]
struct Stock {
    root: usize,
    objects: Vec<usize>,
    guests: Vec<usize>,
    view_base: usize,
}

fn stock(base: usize) -> Option<Stock> {
    let manager = base + MANAGER;
    let (slots, bitmap) = pool(manager)?;
    if read::<1>(bitmap + STOCK_SLOT / 8)?[0] & (1 << (STOCK_SLOT % 8)) == 0 {
        return None;
    }
    let root = ptr(slots, STOCK_SLOT * 8)?;
    if [0x28, 0x2A, 0x38, 0x3A].iter().any(|&o| half(root, o) != Some(46)) {
        return None;
    }
    let (keys, values) = (ptr(root, 0x20)?, ptr(root, 0x30)?);
    let view_base = ptr(base, 0x0A94_3AA8)?;
    let mut objects = Vec::with_capacity(46);
    let mut guests = Vec::with_capacity(46);
    for (i, &key) in STOCK_KEYS.iter().enumerate() {
        if word(keys, i * 4)? != key {
            return None;
        }
        let object = ptr(values, i * 8)?;
        if objects.contains(&object) || ptr(object, 0)? != base + TEXTURE_VT || ptr(object, 0x50)? != base + VIEW_VT {
            return None;
        }
        let guest = ptr(object, 0x68)?;
        if STOCK_ICONS.contains(&key)
            && (half(object, 0x38)? != 64 || half(object, 0x3A)? != 64 || read::<1>(object + 0x3F)? != [0x4D] || !view_ok(view_base, guest))
        {
            return None;
        }
        objects.push(object);
        guests.push(guest);
    }
    (registry(manager, ICON_BANK)?? & MASK == STOCK_SLOT as u32).then_some(Stock { root, objects, guests, view_base })
}

/// The store's pool: its slots and their in-use bits.
fn pool(manager: usize) -> Option<(usize, usize)> {
    if read::<8>(manager + 0x18)? != *b"TxdStore" || word(manager, 0x40)? != 8 || word(manager, 0x44)? != SLOTS_MAX as u32 {
        return None;
    }
    Some((ptr(manager, 0x38)?, ptr(manager, 0x60)?))
}

/// The slot handle registered under `bank`: `Some(None)` when there is none,
/// `None` when the registry cannot be read as expected.
fn registry(manager: usize, bank: usize) -> Option<Option<u32>> {
    let n = word(manager, 0x98)?;
    if !(1..=0x40_0000).contains(&n) {
        return None;
    }
    let (heads, entries) = (ptr(manager, 0x90)?, ptr(manager, 0x80)?);
    let mut i = word(heads, (bank % n as usize) * 4)?;
    let mut seen = Vec::with_capacity(64);
    for _ in 0..64 {
        if i == u32::MAX {
            return Some(None);
        }
        if i >= 0x40_0000 || seen.contains(&i) {
            return None;
        }
        seen.push(i);
        let at = i as usize * 16;
        if ptr(entries, at)? == bank {
            return Some(Some(word(entries, at + 8)?));
        }
        i = word(entries, at + 12)?;
    }
    None
}

fn root_at(manager: usize, handle: u32) -> Option<usize> {
    let i = (handle & MASK) as usize;
    if i >= SLOTS_MAX || handle == u32::MAX {
        return None;
    }
    let (slots, bitmap) = pool(manager)?;
    if read::<1>(bitmap.checked_add(i / 8)?)?[0] & (1 << (i % 8)) == 0 {
        return None;
    }
    ptr(slots, i * 8).filter(|&p| p != 0)
}

/// Whether a jump at `at` (`E9 rel32`, then `CC`) lands in executable code
/// outside the program: ours in its place.
fn jumps_out(base: usize, at: usize) -> bool {
    let Some(b) = read::<6>(at) else { return false };
    if b[0] != 0xE9 || b[5] != 0xCC {
        return false;
    }
    let rel = i32::from_le_bytes([b[1], b[2], b[3], b[4]]) as isize;
    let to = (at as isize + 5 + rel) as usize;
    !in_image(base, to) && executable(to)
}

fn checks(base: usize) -> Result<(), &'static str> {
    if !super::code(base + FACTORY, "E9 4B 70 14 FB")
        || !super::code(base + FACTORY_BODY, "41 57 41 56 41 55 41 54 56 57 55 53 48 83 EC 68")
        || !super::code(base + CREATE_RESOURCE, "41 57 41 56 41 54 56 57 55 53 48 81 EC E0 00 00")
    {
        return Err("texture factory");
    }
    // The title's own call with initial data: map 2, bind 8.
    if !super::code(base + 0x0225_8D41, "C7 44 24 28 08 00 00 00 E8 12 C1 FA 02") {
        return Err("initial-data call");
    }
    // (Ours where textures are streamed our way, else the engine's own.)
    if !jumps_out(base, base + VIEW_WRITE) && !super::code(base + VIEW_WRITE, "41 56 56 57 55 53 48 81 EC C0 00 00 00") {
        return Err("view writer");
    }
    let device = ptr(base, 0x0875_9D00).ok_or("device")?;
    let table = ptr(device, 0).ok_or("device table")?;
    for o in [0x18, 0x80, 0x88, 0x90, 0xA0, 0xA8, 0x230, 0x238] {
        let f = ptr(table, o).ok_or("device slot")?;
        if in_image(base, f) || !executable(f) {
            return Err("device slot not ours");
        }
    }
    let placed = ptr(base, 0x075D_F048).ok_or("placed device")?;
    let f = ptr(ptr(placed, 0).ok_or("placed device table")?, 0x428).ok_or("placed device slot")?;
    if !executable(f) {
        return Err("placed device slot");
    }
    let dictionary = [
        (CTOR, "56 48 83 EC 20 48 89 CE E8 B3 BF 04 03 48 8D 05"),
        (DICT_INSERT, "56 57 53 48 83 EC 30 48 89 CF 89 54 24 24 4C 89"),
        (0x05C0_6260, "56 57 55 53 48 83 EC 28 0F B7 41 08 66 3B 41 0A"),
        (0x05C0_6350, "56 57 55 53 48 83 EC 48 C5 F9 7F 7C 24 30 C5 F9"),
        (0x0003_B530, "81 E2 FF FF 3F 00 41 B8 FF FF FF FF 48 8B 41 60"),
        (REGISTER, REGISTER_CODE),
        (0x0274_E9AF, REGISTER_CALLER_CODE),
        (0x0076_C8DF, PROPERTY_CODE),
        (0x01DF_8566, "E8 C5 EB 19 03"),
        (ADD_REF, "66 F0 FF 41 46 C3"),
    ];
    if !dictionary.iter().all(|&(rva, c)| super::code(base + rva, c))
        || ![ALLOC, 0x04D9_EDB0, 0x05A9_2000, 0x0528_D8A0].iter().all(|&r| executable(base + r))
    {
        return Err("dictionary code");
    }
    let manager = base + MANAGER;
    let table = ptr(manager, 0).ok_or("store table")?;
    if !in_image(base, table) || ![0xE0, 0x100, 0x108].iter().all(|&o| ptr(table, o).is_some_and(|p| in_image(base, p) && executable(p))) {
        return Err("store functions");
    }
    // The icon widget's picture key at +0x190 (its getter and descriptor).
    if ptr(base + ICON_CLASS, 16) != Some(base + 0x0059_3200)
        || read::<8>(base + 0x0059_3200) != Some([0x48, 0x8B, 0x05, 0x21, 0xE0, 0x2B, 0x06, 0xC3])
        || word(base + 0x0685_129F, 0x10) != Some(0x190)
        || word(base + 0x0685_129F, 0x18) != Some(0x5AAE_9029)
    {
        return Err("icon property");
    }
    Ok(())
}

/// A 64 x 64 RGBA8 texture of `px` made by the title's factory, checked to be
/// a new texture with a view of its own.
unsafe fn texture(base: usize, px: &'static Pixels, stock: &Stock) -> Result<usize, &'static str> {
    #[repr(C, align(16))]
    struct Desc([u8; 16]);
    #[repr(C, align(16))]
    struct Placement([u64; 6]);
    #[repr(C, align(16))]
    struct Clear([u8; 16]);
    type Create = unsafe extern "system" fn(u64, *const Desc, u32, u32, *const Placement, u32, u8, *const Clear, usize, usize) -> usize;
    // 2D, 64 x 64, one layer, RGBA8 (0x1C), linear, one level.
    let desc = Desc([64, 0, 64, 0, 1, 0, 1, 0x1C, 0, 0, 1, 0, 0, 0, 0, 0]);
    let placement = Placement([px.0.as_ptr() as u64, 16384, 0, 0, 0, 0]);
    let clear = Clear([0; 16]);
    // SAFETY: the factory checked in `checks`, called with the arguments the
    // title's own initial-data call passes; the blocks outlive the call.
    let object = unsafe {
        let create: Create = std::mem::transmute(base + FACTORY);
        create(0, &desc, 0, 2, &placement, 8, 0, &clear, 0, 0)
    };
    if object == 0 {
        return Err("factory gave none");
    }
    if stock.objects.contains(&object)
        || ptr(object, 0) != Some(base + TEXTURE_VT)
        || half(object, 0x38) != Some(64)
        || half(object, 0x3A) != Some(64)
        || read::<1>(object + 0x3F) != Some([0x1C])
        || read::<1>(object + 0x42) != Some([1])
    {
        return Err("new texture not as asked");
    }
    let view = ptr(object, 0x28).ok_or("view")?;
    if ptr(view, 0) != Some(base + VIEW_VT) || ptr(view, 8) != Some(object) {
        return Err("texture and view");
    }
    let guest = ptr(view, 0x18).ok_or("guest view")?;
    if !view_ok(stock.view_base, guest) || stock.guests.contains(&guest) {
        return Err("guest view not its own");
    }
    Ok(object)
}

/// A picture's two textures in a new dictionary of the title's class, registered in a
/// fresh slot of the store under its name.
unsafe fn register(base: usize, picture: &Picture, objects: [usize; 2], before: &Stock) -> Result<usize, &'static str> {
    type Alloc = unsafe extern "system" fn(usize) -> usize;
    type Ctor = unsafe extern "system" fn(usize) -> usize;
    type Insert = unsafe extern "system" fn(usize, u32, usize) -> u8;
    type AddRef = unsafe extern "system" fn(usize);
    type Register = unsafe extern "system" fn(*mut usize, *mut u32, u64, usize);
    let manager = base + MANAGER;
    // SAFETY: functions checked in `checks`, called as the title calls them.
    let (alloc, ctor, insert, add_ref, register): (Alloc, Ctor, Insert, AddRef, Register) = unsafe {
        (
            std::mem::transmute(base + ALLOC),
            std::mem::transmute(base + CTOR),
            std::mem::transmute(base + DICT_INSERT),
            std::mem::transmute(base + ADD_REF),
            std::mem::transmute(base + REGISTER),
        )
    };
    let mem = unsafe { alloc(0x40) };
    if mem == 0 || mem == before.root {
        return Err("allocation");
    }
    let root = unsafe { ctor(mem) };
    if root != mem
        || ptr(root, 0) != Some(base + DICTIONARY_VT)
        || word(root, 0x18) != Some(1)
        || ptr(root, 0x10) != Some(0)
        || half(root, 0x28) != Some(0)
        || half(root, 0x38) != Some(0)
    {
        return Err("dictionary not as made");
    }
    let mut entries = [(picture.keys[0], objects[0]), (picture.keys[1], objects[1])];
    entries.sort_unstable_by_key(|e| e.0);
    for (i, &(key, object)) in entries.iter().enumerate() {
        let refs = half(object, 0x46).ok_or("texture count")?;
        if refs >= 0xFFF0 || unsafe { insert(root, key, object) } == 0 {
            return Err("dictionary insert");
        }
        unsafe { add_ref(object) };
        if half(root, 0x28) != Some(i as u16 + 1) || half(root, 0x38) != Some(i as u16 + 1) || half(object, 0x46) != Some(refs + 1) {
            return Err("dictionary after insert");
        }
    }
    if stock(base).as_ref() != Some(before) || registry(manager, picture.bank) != Some(None) {
        return Err("store changed before registering");
    }
    let (_, bitmap) = pool(manager).ok_or("pool")?;
    let bits = read::<1125>(bitmap).ok_or("pool bits")?;
    if bits.iter().all(|&b| b == 0xFF) {
        return Err("store full");
    }
    let mut at = manager;
    let mut handle = MASK;
    unsafe { register(&mut at, &mut handle, picture.bank as u64, root) };
    let i = (handle & MASK) as usize;
    if at != manager || i >= SLOTS_MAX || i == STOCK_SLOT || bits[i / 8] & (1 << (i % 8)) != 0 {
        return Err("no fresh slot");
    }
    // The registry keeps the slot with bits of its own above it: the slot is what must match.
    if !registry(manager, picture.bank).flatten().is_some_and(|h| h & MASK == handle & MASK) {
        return Err("our name not found after registering");
    }
    if root_at(manager, handle) != Some(root) {
        return Err("our slot holds another dictionary");
    }
    if stock(base).as_ref() != Some(before) {
        return Err("stock changed by registering");
    }
    Ok(root)
}

/// Makes a picture's textures and dictionary once; whether they are there.
unsafe fn ready(base: usize, picture: &Picture) -> bool {
    if picture.ready.get().is_some() {
        return true;
    }
    if picture.tried.swap(true, O) {
        return false;
    }
    let made = (|| -> Result<usize, &'static str> {
        checks(base)?;
        let before = stock(base).ok_or("stock dictionary")?;
        if registry(base + MANAGER, picture.bank) != Some(None) {
            return Err("our name already registered");
        }
        let normal = (picture.pixels)(false).ok_or("picture")?;
        let focus = (picture.pixels)(true).ok_or("picture")?;
        let a = unsafe { texture(base, normal, &before) }?;
        if stock(base).as_ref() != Some(&before) {
            return Err("stock changed");
        }
        let b = unsafe { texture(base, focus, &before) }?;
        if a == b || stock(base).as_ref() != Some(&before) {
            return Err("textures");
        }
        unsafe { register(base, picture, [a, b], &before) }
    })();
    match made {
        Ok(root) => {
            tracing::info!(root = format_args!("{root:#x}"), picture = picture.name, "pause menu entries: picture ready");
            picture.ready.set(root).is_ok()
        }
        Err(why) => {
            tracing::warn!(why, picture = picture.name, "pause menu entries: picture not made (the Settings' icon stays)");
            false
        }
    }
}

/// The copy's one icon widget showing `key` of `bank`.
fn icon(nodes: &[(usize, usize)], bank: usize, key: u32) -> Option<usize> {
    let mut found = nodes.iter().filter(|&&(_, k)| k == ICON_CLASS).map(|&(p, _)| p).filter(|&p| ptr(p, 0x188) == Some(bank) && word(p, 0x190) == Some(key));
    let p = found.next()?;
    found.next().is_none().then_some(p)
}

/// Points the copy's two icon widgets (`nodes`, before its init, none of them
/// the stock row's) at `picture`. False leaves them as they are.
///
/// # Safety
/// On the title's UI thread, with `nodes` the copy's widgets and their classes.
pub(super) unsafe fn retarget(base: usize, picture: &Picture, nodes: &[(usize, usize)], stock_widgets: &std::collections::HashSet<usize>) -> bool {
    // SAFETY: by contract.
    point(picture, nodes, stock_widgets, || unsafe { ready(base, picture) })
}

/// [`retarget`], with the making of the picture left to `made`.
fn point(picture: &Picture, nodes: &[(usize, usize)], stock_widgets: &std::collections::HashSet<usize>, made: impl FnOnce() -> bool) -> bool {
    let normal = icon(nodes, ICON_BANK, SETTINGS_KEY).filter(|&p| word(p, 0x134) == Some(ICON_NODE_ID));
    let focus = icon(nodes, ICON_BANK, SETTINGS_FOCUS_KEY);
    let (Some(normal), Some(focus)) = (normal, focus) else {
        tracing::info!(picture = picture.name, "pause menu entries: picture skipped (the copy's icons not found once)");
        return false;
    };
    let idle = |p: usize, key: u32| matches!(word(p, 0x180), Some(0)) || word(p, 0x180) == Some(key);
    if normal == focus || stock_widgets.contains(&normal) || stock_widgets.contains(&focus) || !idle(normal, SETTINGS_KEY) || !idle(focus, SETTINGS_FOCUS_KEY) {
        tracing::info!(picture = picture.name, "pause menu entries: picture skipped (the copy's icons not its own)");
        return false;
    }
    if !made() {
        return false;
    }
    for (p, old, new) in [(normal, SETTINGS_KEY, picture.keys[0]), (focus, SETTINGS_FOCUS_KEY, picture.keys[1])] {
        if !replace_word(p + 0x188, ICON_BANK, picture.bank) {
            return false;
        }
        if !replace_u32(p + 0x190, old, new) {
            let _ = replace_word(p + 0x188, picture.bank, ICON_BANK);
            return false;
        }
    }
    tracing::info!(picture = picture.name, "pause menu entries: picture on the entry");
    true
}

#[cfg(test)]
mod tests {
    #[test]
    fn both_pictures_fill_64_by_64() {
        for alpha in [super::NORMAL_ALPHA, super::FOCUS_ALPHA] {
            assert_eq!(alpha.chunks_exact(2).map(|p| usize::from(p[0])).sum::<usize>(), 4096);
            assert!(super::pixels(alpha).is_some());
        }
    }

    #[test]
    fn our_keys_and_name_are_not_the_stock_ones() {
        assert!(!super::STOCK_KEYS.contains(&super::NORMAL) && !super::STOCK_KEYS.contains(&super::FOCUS));
        assert!(super::STOCK_KEYS.windows(2).all(|w| w[0] < w[1]));
        assert_ne!(super::BANK, super::ICON_BANK);
    }

    #[test]
    fn exit_games_icon_is_not_the_settings_rows() {
        use super::{ICON_BANK, ICON_CLASS, ICON_NODE_ID, SETTINGS_FOCUS_KEY, SETTINGS_KEY};
        // The copy's two icon widgets, as they come out of the copying.
        let widget = |key: u32, id: u32| {
            let mut w = Box::new([0u64; 0x40]);
            w[0x188 / 8] = ICON_BANK as u64;
            // (+0x190 the key, +0x134 the node's id.)
            w[0x190 / 8] = u64::from(key);
            w[0x130 / 8] = u64::from(id) << 32;
            w
        };
        let (normal, focus) = (widget(SETTINGS_KEY, ICON_NODE_ID), widget(SETTINGS_FOCUS_KEY, 0));
        let nodes = [(normal.as_ptr() as usize, ICON_CLASS), (focus.as_ptr() as usize, ICON_CLASS)];
        let power = super::of(super::super::EXIT_LABEL).expect("Exit Game has a picture");
        assert!(super::point(power, &nodes, &Default::default(), || true));
        for ((node, _), stock) in nodes.into_iter().zip([SETTINGS_KEY, SETTINGS_FOCUS_KEY]) {
            assert_ne!(super::word(node, 0x190), Some(stock));
            assert_ne!(super::ptr(node, 0x188), Some(ICON_BANK));
            assert_eq!(super::ptr(node, 0x188), Some(power.bank));
        }
        assert!(super::of(super::super::MENU_LABEL).is_none());
    }

    #[test]
    fn the_power_sign_is_its_own_picture() {
        let power = &super::POWER;
        assert!(power.bank != super::ICON_BANK && power.bank != super::BANK);
        assert!(power.keys.iter().all(|k| !super::STOCK_KEYS.contains(k)) && power.keys[0] != power.keys[1]);
        let [normal, chosen] = [false, true].map(|c| (power.pixels)(c).unwrap());
        let alpha = |p: &super::Pixels, x: usize, y: usize| p.0[(y * 64 + x) * 4 + 3];
        for p in [normal, chosen] {
            // The bar, the ring below, the middle, a corner and the opening beside the bar.
            assert_eq!([(32, 12), (32, 56), (32, 44), (1, 1), (24, 16)].map(|(x, y)| alpha(p, x, y)), [255, 255, 0, 0, 0]);
        }
        let ink = |p: &super::Pixels| p.0.chunks_exact(4).map(|t| usize::from(t[3])).sum::<usize>();
        assert!(ink(chosen) > ink(normal));
    }
}
