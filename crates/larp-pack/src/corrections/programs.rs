// From EngineHook 3.5.0 (GPL-3.0-or-later); adapted for Tequila.
//! The programs of each row, by the digest their containers carry. (Those of the probes' rays stand with their row, `probe_rays.rs`.)

const fn digests<const N: usize>(of: [u128; N]) -> [[u8; 16]; N] {
    let mut out = [[0; 16]; N];
    let mut n = 0;
    while n < N {
        out[n] = of[n].to_be_bytes();
        n += 1;
    }
    out
}

#[rustfmt::skip]
pub(super) const CUTOUT_SHADOWS: [[u8; 16]; 20] = digests([
    0x11bc9eb74dd9e72cba91a4701fd2de91,
    0x0ec392cd8a83f758a25a3c1470b14506,
    0x307c85a98da880f25de6f5210506df05,
    0x7e9f4d75149c5673624656daa620e24b,
    0x7ccbdae06eb26d2d9c8e6f64318dcde0,
    0x2ad7470b13cdd9d426de18e44f44b268,
    0x77214f3b48003ff71cd87e1db9834e97,
    0x778382c7ea6d0871435ffae588954d71,
    0x9ee0d6f8fd87f7de5b7823ff4eac8989,
    0xa62d11a6bef57571a1ab8e73e10c470b,
    0x60f65a0739c06c35e7c51c8855d32c22,
    0x7fbe6e1dfe06a3a5f555fe8fc09ac543,
    0xbb600289cbf42b0a5e98cd9cbeb14044,
    0x2b0e7e48c95b73f6783a261cb172ba92,
    0x6d393f01c84304589f80d9016b0818a1,
    0xe62c742141f08a759eb5602bca558f9c,
    0xe31db7cdb04110ddc674fd0ced8e18ae,
    0x9dd5b69273710bd8f0f65c96d3b9e886,
    0x89db99696fc99a870da2b1c2491463d5,
    0xb0e8dc468c126be7fb590f9351e1eeea,
]);

#[rustfmt::skip]
pub(super) const DROP_FADE: [[u8; 16]; 1] = digests([
    0xe2a4e9dd8e8d22e5ea384a4eb9864928,
]);

#[rustfmt::skip]
pub(super) const FOG_LAMP_TILES: [[u8; 16]; 34] = digests([
    0x0c9cfd1d7519cd5289bc67115a491b57,
    0x104f89040d0eea10ebbb24150aea8259,
    0x1bf8d215a344a7e99d38becc060984e6,
    0x1d00749fa2d1883347c4a4d056a4f864,
    0x2fe15c6ebfcdd22c798f65b6a00f3789,
    0x356c30636cd001d0c72c546184aa0355,
    0x45717c3f1493773d16a8a449d8e6f32f,
    0x5b015d931c199162f85bf2dff226972c,
    0x5cb53cb80fec4ae663cda4bd723b2644,
    0x5e8a1ce4c101247646d5f7886f658243,
    0x6bf5565fab251ceb8040ee0d31e0a465,
    0x6cad01081368f92424947fff3fca103b,
    0x6e181c562c48c07159fd2384baf02550,
    0x6e3a2b783bc3e6bd028d5f10abc459f4,
    0x73f121bd3f805079e502123674914687,
    0x7c9a75a749b639f09b8ee2b63aeeeeb6,
    0x88a15ef825aa30f5900dafdbe7ccc633,
    0x89b325ec22733a66440b8930b218128c,
    0x8a439421a496f842d8ab539cf7438528,
    0xa28cfdc1ed6f1160d2fca69282583dec,
    0xa4c46cf4002b6f88073a9cc3c8631187,
    0xb988b1c640f56af55856ba9d25f281e8,
    0xc019e657bf9f2545d9dea2fbbe5bc61c,
    0xc1b264b2a319f1a970cab1df34d30d81,
    0xd4c8a54ddfac55703bc44809fdf3eb25,
    0xd5692c1eb31abbfe152faeab73013624,
    0xd6d54794280a5be368bc1e89a9af7178,
    0xd774fbd1b42f623d6c1bd3ef25f0b875,
    0xe0dc5b7fd5988a671c38766ea0a79c74,
    0xe6ddf43c22ef7cfadacfe2025faa4060,
    0xf36d6204d2e717de0614f3609e7e25be,
    0xf4e1382cae6b87d3f2f8fbddfb3e9d9b,
    0xf83d7a833b0d473d0d8da751920f8273,
    0xfd5513a6699bd4cc968f1a9aa3cb0d97,
]);

#[rustfmt::skip]
pub(super) const LAMP_TILES: [[u8; 16]; 1] = digests([
    0xae97ca4d1aafd19a478a2ac579193506,
]);

#[rustfmt::skip]
pub(super) const LIGHT_TEXELS: [[u8; 16]; 1] = digests([
    0xa3f69c7754192c888a7498b97285f0a8,
]);

#[rustfmt::skip]
pub(super) const PROBE_DEPTHS: [[u8; 16]; 2] = digests([
    0xdba59a0d9f3fb0bf54e0084554162d4c,
    0x521283e50211e301e7faed9e0299dc22,
]);

#[rustfmt::skip]
pub(super) const RAY_RECORDS: [[u8; 16]; 31] = digests([
    0x003252d6c545a5d73bbb65aebee4d82f,
    0x02e8f793d1d56422f3d834e9f5b2f5aa,
    0x0588a5453226b3bd8a99d258651fe77f,
    0x1376d37ac5312faf96aed873be2f2ef1,
    0x1dbb152ba86a3f78202086ea16eead2a,
    0x2adc72bc50cdfc044ce7da4b0cf22c30,
    0x33f4d86f45f9186abc1fce2d843c018b,
    0x44d0765de209d0767fe483b2948bcddd,
    0x4c8e6b60bd8af9efed3a63f27855cfc4,
    0x4ea38322328b3470cb43fe6ee4adb9df,
    0x5a1d0c0069d702692326084fc5937a54,
    0x619a364ff741177dd9d424536db0e71a,
    0x73682c7e5bb2574b4ef8f1a091cc4732,
    0x87151e32d61955e424e15495ecaef153,
    0x8ba8969c970f9788d566bb034f44198f,
    0x8f62b5d5ce6bdc23820c428396d2fd61,
    0xa3d7a44a0e12b4cbeeb416038dd88011,
    0xad9b9601bb2b2a5e7a77fbdc6a441260,
    0xb3b8ff8d355285ee91d895e7af660f59,
    0xb4e5cd9e7821f8df006ad59288a3f3e8,
    0xb510f3a238594f7d006ffe785f3dcd5d,
    0xbb22a4e8fa7bbdf76e3016eccb0f746a,
    0xc9ba3fca4be44945f4e11152311c0059,
    0xd923ed25c5d8a39b15ebb3281bed6053,
    0xe0007088eb2904c5f2625aa7422e392b,
    0xe02eae8ec1dacc87164411c80857f8d8,
    0xe05f95f412cda57445f9f47de70d61dc,
    0xe0780d94c5f29e93d120bd1d7951ed41,
    0xe165fd06c1d215559910e035cf67ced9,
    0xedeb7ce8a35123150ee5bf4e174b46d6,
    0xf859d239ed43aacaae0042af3a1ef52b,
]);

#[rustfmt::skip]
pub(super) const SKIN_TILES: [[u8; 16]; 5] = digests([
    0x1ab2e71cfabb6af987f9cfedc79930bb,
    0xca1dde858c345bd316003ebadc18d9c1,
    0xbd40f78439c248fa69fc1471bc3a2fe0,
    0xf3ca679185af1571a7107a65f53066b2,
    0xf415e2ec6efd17759ced753c156e0c90,
]);

#[rustfmt::skip]
pub(super) const TURNED_PROBES: [[u8; 16]; 1] = digests([
    0x4a5bbe53b486269f22069712ad5299d8,
]);

#[rustfmt::skip]
pub(super) const UNTRACED_NEIGHBOURS: [[u8; 16]; 1] = digests([
    0x4760171541e027a3741102a478b9ca3e,
]);

#[rustfmt::skip]
pub(super) const MOVING_LIGHT: [[u8; 16]; 2] = digests([
    0xe64945548af684d9bbc819472271d5f7,
    0x39f4c2a21a3053fd81148d27c1d3e95d,
]);

#[rustfmt::skip]
pub(super) const STEADY_HALOS: [[u8; 16]; 1] = digests([
    0xdf41aba1af01002298e727b49de58c8e,
]);

#[rustfmt::skip]
pub(super) const WATER_TEXEL: [[u8; 16]; 3] = digests([
    0x9572cd74784388d067270d12029912c4,
    0x1e3c4cf1c70382f80e684b74d739a847,
    0x44afe0be81ef023e0e7f4758b06d9622,
]);
