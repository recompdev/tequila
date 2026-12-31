//! `native.pack`: the finished PC programs of the whole game in one file.
//!
//! The file, all numbers little endian: `HUSTLER2`, the number of programs (u32), nought (u32); for each program 56 bytes, by rising key:
//! hash (u64), stage (u8, the order of [`Stage`]), form (u8), nought (u16), length of the code (u32), place in the file (u64), 24 bytes
//! that mark what it was made from, length of the binding data (u32), nought (u32); then for each its binding data and its code, a DXIL
//! container.
//!
//! It is mapped, not read: 800 MB of which a place of the game needs a few dozen, and the driver takes the code from where it lies.
//! A program's binding data is read when it is first asked for and kept.
//!
//! For the usual form, a swap folder wins over verified DXIL embedded in the executable, then the pack supplies form 83 or 0.
//! `LARP_PC_NATIVE_SHADERS=0` disables only the embedded programs. Explicit requests for the title's own programs still apply.
//! `LARP_PC_ROAD_NORMALS=0` returns just the concrete road pixel and quad programs to the pack.
//! `LARP_PC_MESH_2EE0=1` opts back into the embedded `2ee026ab4e20bbd5` mesh override (off by default).
//! `LARP_PC_FOLIAGE_NATIVE=0` returns the Root-Promoted `-Gis` prop foliage mesh overrides (`adc5c689`, `89a62261`) to the pack.
//! `LARP_PC_PLANTS_LAZY=0` returns the lazy-wind grass and ground-plant mesh overrides (`a6a6702e`, `df4b2c77`) to the pack.
//! `LARP_PC_GBUFFER_NATIVE=0` returns the embedded `-Gis` G-buffer mesh and pixel/quad overrides to the pack.
//!
//! Of the forms two are of use here. [`USUAL`] is the program as it is. [`JOINED`] is one half of a pair of a mesh and a pixel program
//! whose values between them would not fit a mesh program's output if the mesh program handed on all it can: there the usual mesh program
//! hands on its positions alone (what the depth passes want), and the joined one the values the pixel program reads. A joined program
//! reads the same bindings as its usual form, so the file has none beside it. [`super::joined`] says which are whose.
//! Forms 80 to 95 are whole programs with bindings of their own, for a setting that wants a program otherwise ([`Pack::second`]).
use std::cmp::Ordering;
use std::fs::File;
use std::ops::Deref;
use std::os::windows::io::AsRawHandle;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::System::Memory::{
    CreateFileMappingW, FILE_MAP_READ, MEMORY_MAPPED_VIEW_ADDRESS, MapViewOfFile, PAGE_READONLY, PrefetchVirtualMemory, UnmapViewOfFile,
    WIN32_MEMORY_RANGE_ENTRY,
};
use windows::Win32::System::Threading::GetCurrentProcess;

use super::bindings::Bindings;
use super::desc::Stage;
use super::theirs;

const TAG: &[u8; 8] = b"HUSTLER2";
const HEAD: usize = 16;
const ENTRY: usize = 56;
const STAGES: [Stage; 5] = [Stage::Quad, Stage::Vertex, Stage::Pixel, Stage::Compute, Stage::Mesh];

/// A program as it is.
const USUAL: u8 = 0;
/// One half of a mesh and pixel pair joined with each other.
const JOINED: u8 = 2;
/// One half of a mesh and pixel pair that hands its 16-bit values on two to a dword.
const PACKED: u8 = 3;
/// Darner a16566f (GPL-3.0-or-later). Form 3 on compute programs only.
const PLAIN: u8 = 3;
/// The forms a setting puts in the place of the usual one. `native/docs/MAKING_THE_PACK.md` has which program has which.
const SECOND: std::ops::RangeInclusive<u8> = 80..=95;
/// Hands Ray Reconstruction the reflection rays raw: for Max Ray Tracing.
pub const REFLECTIONS: u8 = 80;
/// Hands Ray Reconstruction the shadow rays raw: for `LARP_RAW_SHADOWS`.
pub const RAW_SHADOWS: u8 = 81;
/// The title's own program where the usual form is one of ours.
pub const TITLES: u8 = 82;
/// Ours in the terms of the title's own, which has the usual form ([`theirs::instead`]), and the same for the packed form.
pub const NATIVE: u8 = 83;
const NATIVE_PACKED: u8 = 84;
pub(super) const FINE_HAIR: u8 = 85;
pub(super) const STRANDS: u64 = 0x1df9_1ec8_1a67_8fd0;
pub(super) const HAIR_BLUR: u64 = 0x3c0e_9845_3749_9224;
/// Pipeline keys used only by the live prover, outside the on-disk forms.
/// Read form 0 literally for one stage and leave its partner as played.
pub(super) const PROVE_FIRST: u8 = 254;
pub(super) const PROVE_PIXEL: u8 = 255;

/// The file in memory, for as long as anything of it is in use.
struct Map {
    at: *const u8,
    len: usize,
}
// SAFETY: a read-only view of a file, unmapped by the last owner.
unsafe impl Send for Map {}
// SAFETY: as above, nobody writes it.
unsafe impl Sync for Map {}

impl Map {
    fn of(path: &Path) -> Result<Self, String> {
        let file = File::open(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let len = file.metadata().map_err(|e| format!("{}: {e}", path.display()))?.len();
        // (An empty file cannot be mapped.)
        if len < HEAD as u64 {
            return Err(format!("{}: {len} bytes are no pack of programs", path.display()));
        }
        // SAFETY: a read-only mapping of the whole open file. The view keeps the mapping and the file alive by itself, so both handles
        // may go. Opened as `File` opens it, others may still replace the file by renaming another over it, but not shorten it while it
        // is mapped.
        let at = unsafe {
            let mapping = CreateFileMappingW(HANDLE(file.as_raw_handle()), None, PAGE_READONLY, 0, 0, None).map_err(|e| format!("{}: {e}", path.display()))?;
            let view = MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0);
            let why = windows::core::Error::from_thread();
            let _ = CloseHandle(mapping);
            if view.Value.is_null() {
                return Err(format!("{}: {why}", path.display()));
            }
            view.Value
        };
        Ok(Self { at: at.cast::<u8>(), len: len as usize })
    }

    fn bytes(&self) -> &[u8] {
        // SAFETY: the view is `len` bytes and lives as long as this.
        unsafe { std::slice::from_raw_parts(self.at, self.len) }
    }
}

impl Drop for Map {
    fn drop(&mut self) {
        // SAFETY: the view made in `of`, unmapped once.
        unsafe {
            let _ = UnmapViewOfFile(MEMORY_MAPPED_VIEW_ADDRESS { Value: self.at.cast_mut().cast() });
        }
    }
}

struct Entry {
    hash: u64,
    stage: Stage,
    form: u8,
    at: usize,
    bindings: usize,
    code: usize,
    read: OnceLock<Result<Arc<Bindings>, String>>,
}

impl Entry {
    fn key(&self) -> (u64, Stage, u8) {
        (self.hash, self.stage, self.form)
    }
}

/// A DXIL container. Mapped programs keep their file alive. Embedded programs live in the executable.
#[derive(Clone)]
pub struct Code(Source);

#[derive(Clone)]
enum Source {
    Mapped { map: Arc<Map>, at: usize, len: usize },
    Embedded(&'static [u8]),
    Renewed(&'static [u8]),
}

impl Deref for Code {
    type Target = [u8];

    fn deref(&self) -> &[u8] {
        match &self.0 {
            Source::Mapped { map, at, len } => &map.bytes()[*at..*at + *len],
            Source::Embedded(bytes) | Source::Renewed(bytes) => bytes,
        }
    }
}

/// Promote only verified usual-form DXIL here (`include_bytes!`). Never discover work in progress in `shaders/native`.
/// Check the shader interface and wave requirements before promotion, as for `larp-pack`'s form 83.
const BUILTIN_NATIVE: &[BuiltinNative] = &[
    BuiltinNative { hash: 0x0c02_8454_b585_43f0, stage: Stage::Compute, expected_binds: "92a48d1eeb3d5a39", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/0c028454b58543f0.compute.dxil") },
    BuiltinNative { hash: 0x191e_caed_66ee_a3b1, stage: Stage::Compute, expected_binds: "6866917a4b866c6d", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/191ecaed66eea3b1.compute.dxil") },
    BuiltinNative { hash: 0x3711_fdad_4565_38a1, stage: Stage::Pixel, expected_binds: "29de5d2dc6a5a9cc", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/3711fdad456538a1.pixel.dxil") },
    BuiltinNative { hash: 0x3711_fdad_4565_38a1, stage: Stage::Quad, expected_binds: "2b5a498b7e774c44", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/3711fdad456538a1.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x422b_8982_321f_5205, stage: Stage::Compute, expected_binds: "1de968086fdc61b2", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/422b8982321f5205.compute.dxil") },
    BuiltinNative { hash: 0x488b_335d_556e_f168, stage: Stage::Pixel, expected_binds: "da0336e6bc753d99", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/488b335d556ef168.pixel.dxil") },
    BuiltinNative { hash: 0x488b_335d_556e_f168, stage: Stage::Quad, expected_binds: "8b0a24977a5f5db1", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/488b335d556ef168.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x4e65_e428_0be4_7b4b, stage: Stage::Compute, expected_binds: "20c79870cda5e15e", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/4e65e4280be47b4b.compute.dxil") },
    BuiltinNative { hash: 0x565c_c0b3_8920_b229, stage: Stage::Compute, expected_binds: "f32b219eb8071872", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/565cc0b38920b229.compute.dxil") },
    BuiltinNative { hash: 0x64ea_0f34_28db_6a24, stage: Stage::Pixel, expected_binds: "2c31cb2df531d714", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/64ea0f3428db6a24.pixel.dxil") },
    BuiltinNative { hash: 0x64ea_0f34_28db_6a24, stage: Stage::Quad, expected_binds: "420737f8a32d2ece", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/64ea0f3428db6a24.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x6539_386a_badf_88c7, stage: Stage::Pixel, expected_binds: "fe1dde6629a58531", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/6539386abadf88c7.pixel.dxil") },
    BuiltinNative { hash: 0x6539_386a_badf_88c7, stage: Stage::Quad, expected_binds: "d7b4eda29c838200", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/6539386abadf88c7.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x84ca_b312_955c_0693, stage: Stage::Compute, expected_binds: "abc0ab29a968e087", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/84cab312955c0693.compute.dxil") },
    BuiltinNative { hash: 0x84fa_3f0e_36ec_63f4, stage: Stage::Pixel, expected_binds: "452d6c98eec1dfd0", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/84fa3f0e36ec63f4.pixel.dxil") },
    BuiltinNative { hash: 0x84fa_3f0e_36ec_63f4, stage: Stage::Quad, expected_binds: "0a57d7f7de663c1c", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/84fa3f0e36ec63f4.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x93cb_d0fb_e56c_13e3, stage: Stage::Compute, expected_binds: "9abbfed6490d9af0", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/93cbd0fbe56c13e3.compute.dxil") },
    BuiltinNative { hash: 0xadb3_ace5_98f9_5ee2, stage: Stage::Mesh, expected_binds: "f70a7a1b8bf530f5", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/adb3ace598f95ee2.mesh.dxil") },
    BuiltinNative { hash: 0xb0e2_93b1_b8fa_5a77, stage: Stage::Pixel, expected_binds: "a937d07d0dd4171d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b0e293b1b8fa5a77.pixel.dxil") },
    BuiltinNative { hash: 0xb0e2_93b1_b8fa_5a77, stage: Stage::Quad, expected_binds: "690d85ca459f05a4", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b0e293b1b8fa5a77.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xb7a8_1f5b_96f4_ca93, stage: Stage::Mesh, expected_binds: "efd5dfb6620129fb", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b7a81f5b96f4ca93.mesh.dxil") },
    BuiltinNative { hash: 0xbad0_1f53_f532_48e5, stage: Stage::Compute, expected_binds: "90df2d24e640da1e", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/bad01f53f53248e5.compute.dxil") },
    BuiltinNative { hash: 0xc7fe_ccae_4e01_e454, stage: Stage::Compute, expected_binds: "2ee5fe0806bc1171", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c7feccae4e01e454.compute.dxil") },
    BuiltinNative { hash: 0xc962_201c_ddbd_d7dd, stage: Stage::Mesh, expected_binds: "04bbb28c82742bd2", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c962201cddbdd7dd.mesh.dxil") },
    BuiltinNative { hash: 0xcb6a_dcc6_da26_13ff, stage: Stage::Compute, expected_binds: "d566036a86e08a74", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/cb6adcc6da2613ff.compute.dxil") },
    BuiltinNative { hash: 0xda22_b2ad_fd4f_76d3, stage: Stage::Mesh, expected_binds: "61c30b48f019d267", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/da22b2adfd4f76d3.mesh.dxil") },
    BuiltinNative { hash: 0xe535_cfd7_baac_93b8, stage: Stage::Compute, expected_binds: "fb593a8f3ae485e7", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/e535cfd7baac93b8.compute.dxil") },
    BuiltinNative { hash: 0xe5e9_af2b_bd2c_006a, stage: Stage::Pixel, expected_binds: "98e705dc77e77434", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/e5e9af2bbd2c006a.pixel.dxil") },
    BuiltinNative { hash: 0xe5e9_af2b_bd2c_006a, stage: Stage::Quad, expected_binds: "9b1b8957a1868ca4", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/e5e9af2bbd2c006a.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xe6d8_226a_6870_f577, stage: Stage::Compute, expected_binds: "7a24bd7ee69b7b4a", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/e6d8226a6870f577.compute.dxil") },
    BuiltinNative { hash: 0xea2e_adde_5509_0b27, stage: Stage::Mesh, expected_binds: "57c21e5923ad785c", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/ea2eadde55090b27.mesh.dxil") },
    BuiltinNative { hash: 0x60aa_3af5_24b8_e3d4, stage: Stage::Pixel, expected_binds: "8ae30cb0c62db5f3", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/60aa3af524b8e3d4.pixel.dxil") },
    BuiltinNative { hash: 0x60aa_3af5_24b8_e3d4, stage: Stage::Quad, expected_binds: "410568fb87aa797b", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/60aa3af524b8e3d4.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x3e28_ebd6_128b_d351, stage: Stage::Compute, expected_binds: "d4d08c5482fc8bc2", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/3e28ebd6128bd351.compute.dxil") },
    BuiltinNative { hash: 0x8f9e_b68d_0c6d_d5cf, stage: Stage::Compute, expected_binds: "777c2c08cbe46f6c", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/8f9eb68d0c6dd5cf.compute.dxil") },
    BuiltinNative { hash: 0x983a_4ff5_b7f5_e8b6, stage: Stage::Pixel, expected_binds: "901e7579600f1d27", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/983a4ff5b7f5e8b6.pixel.dxil") },
    BuiltinNative { hash: 0x983a_4ff5_b7f5_e8b6, stage: Stage::Quad, expected_binds: "f194a2880e21e106", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/983a4ff5b7f5e8b6.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x9c4c_292a_e0e2_57c9, stage: Stage::Pixel, expected_binds: "5d0047155bd35ac8", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9c4c292ae0e257c9.pixel.dxil") },
    BuiltinNative { hash: 0x9c4c_292a_e0e2_57c9, stage: Stage::Quad, expected_binds: "06a36192e6f188fe", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9c4c292ae0e257c9.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x1171_43a2_78e9_a631, stage: Stage::Compute, expected_binds: "d71e40b2de2bb58e", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/117143a278e9a631.compute.dxil") },
    BuiltinNative { hash: 0xa3d1_a26a_d0c8_c2cd, stage: Stage::Compute, expected_binds: "25f52bc05b2cda15", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/a3d1a26ad0c8c2cd.compute.dxil") },
    BuiltinNative { hash: 0x982f_3ccc_d5c0_4294, stage: Stage::Compute, expected_binds: "f7d06c11442b0b9f", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/982f3cccd5c04294.compute.dxil") },
    BuiltinNative { hash: 0xdf11_dcd0_12cd_7382, stage: Stage::Compute, expected_binds: "9772f888c069e84f", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/df11dcd012cd7382.compute.dxil") },
    BuiltinNative { hash: 0x8bbc_bda6_008e_aa37, stage: Stage::Compute, expected_binds: "830e17076b798c16", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/8bbcbda6008eaa37.compute.dxil") },
    BuiltinNative { hash: 0x8cb2_7ccf_2d50_c606, stage: Stage::Compute, expected_binds: "2c0323276486eb40", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/8cb27ccf2d50c606.compute.dxil") },
    BuiltinNative { hash: 0xb2b1_ea29_bc39_87db, stage: Stage::Compute, expected_binds: "fa5a6bc03b9325fb", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b2b1ea29bc3987db.compute.dxil") },
    BuiltinNative { hash: 0x18bb_b989_c875_c8fb, stage: Stage::Mesh, expected_binds: "1ba8627acbc9b0ea", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/18bbb989c875c8fb.mesh.dxil") },
    BuiltinNative { hash: 0x6578_e645_5aa7_bedc, stage: Stage::Pixel, expected_binds: "a8809bcb3b243728", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6578e6455aa7bedc.pixel.dxil") },
    BuiltinNative { hash: 0x6578_e645_5aa7_bedc, stage: Stage::Quad, expected_binds: "0f6ebaef4838ba9c", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6578e6455aa7bedc.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x6800_ca45_31a4_15e8, stage: Stage::Pixel, expected_binds: "802c373505807087", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6800ca4531a415e8.pixel.dxil") },
    BuiltinNative { hash: 0x6800_ca45_31a4_15e8, stage: Stage::Quad, expected_binds: "a00ff4bc84da1c5b", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6800ca4531a415e8.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x6e3d_d0a7_22db_7fbd, stage: Stage::Pixel, expected_binds: "c46ed00c8333c195", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6e3dd0a722db7fbd.pixel.dxil") },
    BuiltinNative { hash: 0x6e3d_d0a7_22db_7fbd, stage: Stage::Quad, expected_binds: "b5b74876f8672744", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6e3dd0a722db7fbd.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x7923_14ea_e4f7_da77, stage: Stage::Mesh, expected_binds: "57c21e5923ad785c", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/792314eae4f7da77.mesh.dxil") },
    BuiltinNative { hash: 0x7bde_fdfd_e461_f6e3, stage: Stage::Pixel, expected_binds: "424d2e3960730684", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/7bdefdfde461f6e3.pixel.dxil") },
    BuiltinNative { hash: 0x7bde_fdfd_e461_f6e3, stage: Stage::Quad, expected_binds: "06273df02bf5ba90", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/7bdefdfde461f6e3.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x3b47_1c12_2be7_9b3e, stage: Stage::Compute, expected_binds: "2b5799969c905409", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/3b471c122be79b3e.compute.dxil") },
    BuiltinNative { hash: 0x6bb4_93a3_9685_ddcc, stage: Stage::Compute, expected_binds: "f531441bff707250", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6bb493a39685ddcc.compute.dxil") },
    BuiltinNative { hash: 0x2f03_a2df_1050_3cef, stage: Stage::Compute, expected_binds: "262d988e35347c52", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/2f03a2df10503cef.compute.dxil") },
    BuiltinNative { hash: 0x7188_3e40_620a_567a, stage: Stage::Compute, expected_binds: "94e130c7c81d1449", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/71883e40620a567a.compute.dxil") },
    BuiltinNative { hash: 0x731a_3917_1b56_8298, stage: Stage::Compute, expected_binds: "4ec1b60230b04c14", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/731a39171b568298.compute.dxil") },
    BuiltinNative { hash: 0xd9fc_b8a4_425f_c59b, stage: Stage::Pixel, expected_binds: "6ff7a4ff3230dc13", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/d9fcb8a4425fc59b.pixel.dxil") },
    BuiltinNative { hash: 0xd9fc_b8a4_425f_c59b, stage: Stage::Quad, expected_binds: "18a7f39701bc0114", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/d9fcb8a4425fc59b.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x0a5e_cfee_6b79_e13b, stage: Stage::Compute, expected_binds: "c75631e35cc7a611", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/0a5ecfee6b79e13b.compute.dxil") },
    BuiltinNative { hash: 0x5a51_983c_7d66_607b, stage: Stage::Compute, expected_binds: "6b90a23f876ee2f5", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/5a51983c7d66607b.compute.dxil") },
    BuiltinNative { hash: 0x5cf0_0dc3_9042_edaf, stage: Stage::Compute, expected_binds: "f30d50412d8d8f93", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/5cf00dc39042edaf.compute.dxil") },
    BuiltinNative { hash: 0x9146_291b_38ea_9ce1, stage: Stage::Compute, expected_binds: "0e5f8ae5df1a1bca", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9146291b38ea9ce1.compute.dxil") },
    BuiltinNative { hash: 0x2dc3_64df_5d32_78b8, stage: Stage::Compute, expected_binds: "ef24d1d76677f6a5", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/2dc364df5d3278b8.compute.dxil") },
    BuiltinNative { hash: 0xf0c9_1b4d_2578_f5bf, stage: Stage::Compute, expected_binds: "9ae29088f7ee485c", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/f0c91b4d2578f5bf.compute.dxil") },
    BuiltinNative { hash: 0x940c_2635_dc13_12f4, stage: Stage::Compute, expected_binds: "75a5d4d05edec7b7", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/940c2635dc1312f4.compute.dxil") },
    BuiltinNative { hash: 0x41b1_fbed_3ee9_b8ff, stage: Stage::Mesh, expected_binds: "6ff622d7dfe76b91", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/41b1fbed3ee9b8ff.mesh.dxil") },
    BuiltinNative { hash: 0xb36c_288f_ccc7_67b0, stage: Stage::Pixel, expected_binds: "e8a59a624a5e5615", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b36c288fccc767b0.pixel.dxil") },
    BuiltinNative { hash: 0xb36c_288f_ccc7_67b0, stage: Stage::Quad, expected_binds: "d689bb90d49978ec", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b36c288fccc767b0.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xd4f7_cbbb_f181_e452, stage: Stage::Pixel, expected_binds: "f2ed702b30a30473", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/d4f7cbbbf181e452.pixel.dxil") },
    BuiltinNative { hash: 0xd4f7_cbbb_f181_e452, stage: Stage::Quad, expected_binds: "f8e43aa648f034b1", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/d4f7cbbbf181e452.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x4ee6_e34d_8e00_8c63, stage: Stage::Mesh, expected_binds: "6ff622d7dfe76b91", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/4ee6e34d8e008c63.mesh.dxil") },
    BuiltinNative { hash: 0x488b_12f5_81b3_7bfc, stage: Stage::Compute, expected_binds: "c421ea068c211d30", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/488b12f581b37bfc.compute.dxil") },
    BuiltinNative { hash: 0x48e7_4d16_cbfa_45e3, stage: Stage::Pixel, expected_binds: "42fdd800ffe05c54", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/48e74d16cbfa45e3.pixel.dxil") },
    BuiltinNative { hash: 0x48e7_4d16_cbfa_45e3, stage: Stage::Quad, expected_binds: "734ee5d5ecc0cbad", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/48e74d16cbfa45e3.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x5b6e_ed17_c131_f881, stage: Stage::Compute, expected_binds: "99f67003c4a64cfc", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/5b6eed17c131f881.compute.dxil") },
    BuiltinNative { hash: 0x59b1_ba49_4f18_c894, stage: Stage::Pixel, expected_binds: "48147ecfac45a228", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/59b1ba494f18c894.pixel.dxil") },
    BuiltinNative { hash: 0x59b1_ba49_4f18_c894, stage: Stage::Quad, expected_binds: "7e6f96ca65c68795", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/59b1ba494f18c894.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xb8ca_32a6_899b_87fb, stage: Stage::Pixel, expected_binds: "1dfd52153e507035", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b8ca32a6899b87fb.pixel.dxil") },
    BuiltinNative { hash: 0xb8ca_32a6_899b_87fb, stage: Stage::Quad, expected_binds: "529db6e87b8570ad", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/b8ca32a6899b87fb.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x36f0_4a4e_d0ad_1d9b, stage: Stage::Compute, expected_binds: "2791dba4c01ecdd3", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/36f04a4ed0ad1d9b.compute.dxil") },
    BuiltinNative { hash: 0x6697_dff1_5287_e544, stage: Stage::Compute, expected_binds: "980e2c557a80231a", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/6697dff15287e544.compute.dxil") },
    BuiltinNative { hash: 0x9037_76ba_469c_8bac, stage: Stage::Mesh, expected_binds: "6dcbfb955968451d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/903776ba469c8bac.mesh.dxil") },
    // LARP_PC_FOLIAGE_NATIVE (default 1): Root-Promoted -Gis prop foliage mesh shaders (0 fast FP ops).
    BuiltinNative { hash: 0xadc5_c689_b055_2cc2, stage: Stage::Mesh, expected_binds: "b974cd88f8f2504e", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/adc5c689b0552cc2.mesh.dxil") },
    BuiltinNative { hash: 0x89a6_2261_7919_c92a, stage: Stage::Mesh, expected_binds: "490668ecf489479e", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/89a622617919c92a.mesh.dxil") },
    BuiltinNative { hash: 0x9b75_e0fb_dd13_c3aa, stage: Stage::Pixel, expected_binds: "c156ded8e9844d5e", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9b75e0fbdd13c3aa.pixel.dxil") },
    BuiltinNative { hash: 0x9b75_e0fb_dd13_c3aa, stage: Stage::Quad, expected_binds: "53c680083aabbd19", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9b75e0fbdd13c3aa.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xf22a_76fc_b967_ee59, stage: Stage::Compute, expected_binds: "85660be026024c58", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/f22a76fcb967ee59.compute.dxil") },
    BuiltinNative { hash: 0xa53a_7977_fe76_2268, stage: Stage::Compute, expected_binds: "450b4f6d387f2093", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/a53a7977fe762268.compute.dxil") },
    BuiltinNative { hash: 0x39f0_e9ae_b156_a61c, stage: Stage::Compute, expected_binds: "358419ff40c52b2e", nvidia_only: true, dxil: include_bytes!("../../shaders/native_overrides/39f0e9aeb156a61c.compute.dxil") },
    BuiltinNative { hash: 0x3e69_92c0_64c7_2c10, stage: Stage::Mesh, expected_binds: "57c21e5923ad785c", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/3e6992c064c72c10.mesh.dxil") },
    BuiltinNative { hash: 0x15c3_4c90_6ac8_b908, stage: Stage::Pixel, expected_binds: "2d59a54e2c6fd7f7", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/15c34c906ac8b908.pixel.dxil") },
    BuiltinNative { hash: 0x15c3_4c90_6ac8_b908, stage: Stage::Quad, expected_binds: "c4a714c739ed6113", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/15c34c906ac8b908.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x1702_071f_810b_ed34, stage: Stage::Pixel, expected_binds: "8ae1c9f9b46b7775", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/1702071f810bed34.pixel.dxil") },
    BuiltinNative { hash: 0x1702_071f_810b_ed34, stage: Stage::Quad, expected_binds: "b042e4a383356aa8", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/1702071f810bed34.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x612d_f297_5f09_11b8, stage: Stage::Pixel, expected_binds: "163559cc203d0dea", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/612df2975f0911b8.pixel.dxil") },
    BuiltinNative { hash: 0x612d_f297_5f09_11b8, stage: Stage::Quad, expected_binds: "a1ab0962dc21d6de", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/612df2975f0911b8.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x6495_2657_564a_c80b, stage: Stage::Pixel, expected_binds: "54cdbeb7fb4d735a", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/64952657564ac80b.pixel.dxil") },
    BuiltinNative { hash: 0x6495_2657_564a_c80b, stage: Stage::Quad, expected_binds: "ef9a96d2905aed7a", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/64952657564ac80b.quad-mask-pixel.dxil") },
    // LARP_PC_PLANTS_LAZY (default 1): Lazy-wind -Gis grass and ground-plant mesh shaders (0 fast FP ops, 0-bit delta).
    BuiltinNative { hash: 0xa6a6_702e_5c2a_8ba9, stage: Stage::Mesh, expected_binds: "624a5db4e8059470", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/a6a6702e5c2a8ba9.mesh.dxil") },
    BuiltinNative { hash: 0xdf4b_2c77_98c1_4c90, stage: Stage::Mesh, expected_binds: "e53d0a6f53887455", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/df4b2c7798c14c90.mesh.dxil") },
    // LARP_PC_GBUFFER_NATIVE (default 1): Verified -Gis G-buffer mesh and pixel/quad shaders (0 fast FP ops).
    BuiltinNative { hash: 0x093c_6454_6c55_554e, stage: Stage::Mesh, expected_binds: "19643c766b5a186b", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/093c64546c55554e.mesh.dxil") },
    BuiltinNative { hash: 0x53a2_a19c_f91c_6088, stage: Stage::Mesh, expected_binds: "44d473c9bc610e08", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/53a2a19cf91c6088.mesh.dxil") },
    BuiltinNative { hash: 0x45f0_8139_6c2c_59ba, stage: Stage::Mesh, expected_binds: "09fbd6a72b066308", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/45f081396c2c59ba.mesh.dxil") },
    BuiltinNative { hash: 0x6308_3c77_7948_927a, stage: Stage::Mesh, expected_binds: "e6f9a02351c92b37", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/63083c777948927a.mesh.dxil") },
    BuiltinNative { hash: 0xc894_89af_d89e_e7f0, stage: Stage::Mesh, expected_binds: "41ad525164eaeffd", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c89489afd89ee7f0.mesh.dxil") },
    BuiltinNative { hash: 0x0d95_a0ce_b34f_c6f1, stage: Stage::Pixel, expected_binds: "a22aa618bf6384cf", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/0d95a0ceb34fc6f1.pixel.dxil") },
    BuiltinNative { hash: 0x0d95_a0ce_b34f_c6f1, stage: Stage::Quad, expected_binds: "7055e06fa89f2f34", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/0d95a0ceb34fc6f1.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x1cd9_bc63_4417_a981, stage: Stage::Pixel, expected_binds: "4d93db00c20d3b89", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/1cd9bc634417a981.pixel.dxil") },
    BuiltinNative { hash: 0x1cd9_bc63_4417_a981, stage: Stage::Quad, expected_binds: "51f4f822aafab98d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/1cd9bc634417a981.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x43e2_4028_d4a1_faef, stage: Stage::Pixel, expected_binds: "c2347e4f4c08147b", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/43e24028d4a1faef.pixel.dxil") },
    BuiltinNative { hash: 0x43e2_4028_d4a1_faef, stage: Stage::Quad, expected_binds: "f77064aa9599e34d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/43e24028d4a1faef.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x4b3d_2c8f_7a15_e7a1, stage: Stage::Pixel, expected_binds: "d96030873f8292b3", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/4b3d2c8f7a15e7a1.pixel.dxil") },
    BuiltinNative { hash: 0x4b3d_2c8f_7a15_e7a1, stage: Stage::Quad, expected_binds: "22e13457db6ee132", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/4b3d2c8f7a15e7a1.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x6118_bc6c_af96_212f, stage: Stage::Pixel, expected_binds: "a56f081aed644ce2", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6118bc6caf96212f.pixel.dxil") },
    BuiltinNative { hash: 0x6118_bc6c_af96_212f, stage: Stage::Quad, expected_binds: "f17b66cf5b215ba4", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/6118bc6caf96212f.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x818a_9a0e_c6a5_3abb, stage: Stage::Pixel, expected_binds: "8fcd60a1bda1886a", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/818a9a0ec6a53abb.pixel.dxil") },
    BuiltinNative { hash: 0x818a_9a0e_c6a5_3abb, stage: Stage::Quad, expected_binds: "65f56a38d4efb1b6", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/818a9a0ec6a53abb.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x8b90_1a7f_b38c_169b, stage: Stage::Pixel, expected_binds: "179b483fe5512d50", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/8b901a7fb38c169b.pixel.dxil") },
    BuiltinNative { hash: 0x8b90_1a7f_b38c_169b, stage: Stage::Quad, expected_binds: "20fc81e5192924a2", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/8b901a7fb38c169b.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xa0f0_a3c9_7bd2_074d, stage: Stage::Pixel, expected_binds: "607f1c51ff7410eb", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/a0f0a3c97bd2074d.pixel.dxil") },
    BuiltinNative { hash: 0xa0f0_a3c9_7bd2_074d, stage: Stage::Quad, expected_binds: "e3a7e723a8f06e5d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/a0f0a3c97bd2074d.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xa9a0_b814_cd93_8ec0, stage: Stage::Pixel, expected_binds: "4d93db00c20d3b89", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/a9a0b814cd938ec0.pixel.dxil") },
    BuiltinNative { hash: 0xa9a0_b814_cd93_8ec0, stage: Stage::Quad, expected_binds: "51f4f822aafab98d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/a9a0b814cd938ec0.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x0d9d_1c59_733d_6340, stage: Stage::Mesh, expected_binds: "70d04ed6ba0cf474", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/0d9d1c59733d6340.mesh.dxil") },
    BuiltinNative { hash: 0x0e67_2d60_a143_115e, stage: Stage::Pixel, expected_binds: "73bba4ee9baf1eb2", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/0e672d60a143115e.pixel.dxil") },
    BuiltinNative { hash: 0x0e67_2d60_a143_115e, stage: Stage::Quad, expected_binds: "68f77d3562399819", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/0e672d60a143115e.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x2ee0_26ab_4e20_bbd5, stage: Stage::Mesh, expected_binds: "8e7ba5cea4cf663d", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/2ee026ab4e20bbd5.mesh.dxil") },
    BuiltinNative { hash: 0x321d_411b_20a3_5ef9, stage: Stage::Mesh, expected_binds: "6243898db34608ec", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/321d411b20a35ef9.mesh.dxil") },
    BuiltinNative { hash: 0x573d_1857_e903_fab5, stage: Stage::Pixel, expected_binds: "bc2092d74ff1fcac", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/573d1857e903fab5.pixel.dxil") },
    BuiltinNative { hash: 0x573d_1857_e903_fab5, stage: Stage::Quad, expected_binds: "f42cabc3002da2bd", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/573d1857e903fab5.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0x5c62_24a6_bc3a_4066, stage: Stage::Compute, expected_binds: "26d9d6d93414a1d9", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/5c6224a6bc3a4066.compute.dxil") },
    BuiltinNative { hash: 0x5cde_73a5_84c9_955a, stage: Stage::Mesh, expected_binds: "796bde05973fe1f7", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/5cde73a584c9955a.mesh.dxil") },
    BuiltinNative { hash: 0x6802_9c67_dca0_1425, stage: Stage::Compute, expected_binds: "b5db60922ed8f5ae", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/68029c67dca01425.compute.dxil") },
    BuiltinNative { hash: 0x9e67_b86c_ed35_7358, stage: Stage::Pixel, expected_binds: "c7de3aec975cb4c8", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9e67b86ced357358.pixel.dxil") },
    BuiltinNative { hash: 0x9e67_b86c_ed35_7358, stage: Stage::Quad, expected_binds: "341fdd456031a0d9", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/9e67b86ced357358.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xbfad_8c67_43ac_5977, stage: Stage::Compute, expected_binds: "3847137fa5548efd", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/bfad8c6743ac5977.compute.dxil") },
    BuiltinNative { hash: 0xc944_3dc5_23f5_1e29, stage: Stage::Pixel, expected_binds: "0dab370b0cb23469", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c9443dc523f51e29.pixel.dxil") },
    BuiltinNative { hash: 0xc944_3dc5_23f5_1e29, stage: Stage::Quad, expected_binds: "308f379835fde5ee", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c9443dc523f51e29.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xc94c_4c7b_5775_cc2b, stage: Stage::Pixel, expected_binds: "cef1ee4c8b4bb564", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c94c4c7b5775cc2b.pixel.dxil") },
    BuiltinNative { hash: 0xc94c_4c7b_5775_cc2b, stage: Stage::Quad, expected_binds: "cf9fd3ef6ca52bf6", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/c94c4c7b5775cc2b.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xca2e_b17e_bc82_d5bf, stage: Stage::Mesh, expected_binds: "1f074af35dc199ca", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/ca2eb17ebc82d5bf.mesh.dxil") },
    BuiltinNative { hash: 0xe5a6_ec76_5799_0b89, stage: Stage::Pixel, expected_binds: "a5d7b90b4626ae78", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/e5a6ec7657990b89.pixel.dxil") },
    BuiltinNative { hash: 0xe5a6_ec76_5799_0b89, stage: Stage::Quad, expected_binds: "7e298cd268871ac2", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/e5a6ec7657990b89.quad-mask-pixel.dxil") },
    BuiltinNative { hash: 0xe819_d0b3_1c21_3166, stage: Stage::Pixel, expected_binds: "5ffd2b5aba98ac49", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/e819d0b31c213166.pixel.dxil") },
    BuiltinNative { hash: 0xe819_d0b3_1c21_3166, stage: Stage::Quad, expected_binds: "c5e2251f43c92423", nvidia_only: false, dxil: include_bytes!("../../shaders/native_overrides/e819d0b31c213166.quad-mask-pixel.dxil") },
];

struct BuiltinNative {
    hash: u64,
    stage: Stage,
    /// The source's `// BINDS:` digest of the complete serialized usual-form bindings.
    expected_binds: &'static str,
    nvidia_only: bool,
    dxil: &'static [u8],
}

const ROAD: u64 = 0xd4f7_cbbb_f181_e452;
const MESH_2EE0: u64 = 0x2ee0_26ab_4e20_bbd5;
const FOLIAGE_NATIVE: [u64; 2] = [0xadc5_c689_b055_2cc2, 0x89a6_2261_7919_c92a];
const PLANTS_LAZY: [u64; 2] = [0xa6a6_702e_5c2a_8ba9, 0xdf4b_2c77_98c1_4c90];
const GBUFFER_NATIVE: [u64; 14] = [
    0x093c_6454_6c55_554e, 0x53a2_a19c_f91c_6088, 0x45f0_8139_6c2c_59ba, 0x6308_3c77_7948_927a,
    0xc894_89af_d89e_e7f0, 0x0d95_a0ce_b34f_c6f1, 0x1cd9_bc63_4417_a981, 0x43e2_4028_d4a1_faef,
    0x4b3d_2c8f_7a15_e7a1, 0x6118_bc6c_af96_212f, 0x818a_9a0e_c6a5_3abb, 0x8b90_1a7f_b38c_169b,
    0xa0f0_a3c9_7bd2_074d, 0xa9a0_b814_cd93_8ec0,
];

struct Builtins {
    enabled: bool,
    shaders: &'static [BuiltinNative],
    nvidia: bool,
    road_normals: bool,
    mesh_2ee0: bool,
    foliage_native: bool,
    plants_lazy: bool,
    gbuffer_native: bool,
    /// Tied to this shader configuration and its pack. Only the preparation
    /// process allocates cells, and never for live swap folders.
    usual: Option<OnceLock<Box<[OnceLock<Code>]>>>,
}

fn opt_in(setting: Option<&str>) -> bool {
    setting.is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes"))
}

fn hash_allowed(hash: u64, road_normals: bool, mesh_2ee0: bool, foliage_native: bool, plants_lazy: bool, gbuffer_native: bool) -> bool {
    (road_normals || hash != ROAD)
        && (mesh_2ee0 || hash != MESH_2EE0)
        && (foliage_native || !FOLIAGE_NATIVE.contains(&hash))
        && (plants_lazy || !PLANTS_LAZY.contains(&hash))
        && (gbuffer_native || !GBUFFER_NATIVE.contains(&hash))
}

impl Builtins {
    fn new(shaders: &'static [BuiltinNative], setting: Option<&str>, nvidia: bool) -> Self {
        let off = setting.is_some_and(|s| matches!(s.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
        let road_normals = !std::env::var("LARP_PC_ROAD_NORMALS").is_ok_and(|v| v.trim() == "0");
        let mesh_2ee0 = opt_in(std::env::var("LARP_PC_MESH_2EE0").ok().as_deref());
        let foliage_native = super::dlss_inputs::unless_off(std::env::var("LARP_PC_FOLIAGE_NATIVE").ok().as_deref());
        let plants_lazy = super::dlss_inputs::unless_off(std::env::var("LARP_PC_PLANTS_LAZY").ok().as_deref());
        let gbuffer_native = super::dlss_inputs::unless_off(std::env::var("LARP_PC_GBUFFER_NATIVE").ok().as_deref());
        Self {
            enabled: !off,
            shaders: if off { &[] } else { shaders },
            nvidia,
            road_normals,
            mesh_2ee0,
            foliage_native,
            plants_lazy,
            gbuffer_native,
            usual: super::prepare::fast().then(OnceLock::new),
        }
    }

    fn builtin_native(&self, hash: u64, stage: Stage, bindings_bytes: &[u8]) -> Option<Code> {
        if !hash_allowed(hash, self.road_normals, self.mesh_2ee0, self.foliage_native, self.plants_lazy, self.gbuffer_native) {
            return None;
        }
        let shader = self.shaders.iter().find(|s| s.hash == hash && s.stage == stage && (!s.nvidia_only || self.nvidia))?;
        // A title may itself be form 0. Respect the per-hash exclusions and the separate mesh switch in that case too.
        if theirs::wanted(hash) || (stage == Stage::Mesh && !theirs::instead(hash)) {
            return None;
        }
        let digest = blake3::hash(bindings_bytes).to_hex();
        (shader.expected_binds == &digest[..16]).then_some(Code(Source::Embedded(shader.dxil)))
    }
}

/// Another name when other programs of ours run in the place of the pack's: what is compiled of those before is of no use, and the pack's file says
/// nothing of it.
pub(super) fn ours() -> super::compiled::Name {
    let off = std::env::var("LARP_PC_NATIVE_SHADERS").ok();
    let builtins = Builtins::new(BUILTIN_NATIVE, off.as_deref(), super::is_nvidia());
    let base = named_with(builtins.shaders, builtins.road_normals, builtins.mesh_2ee0, builtins.foliage_native, builtins.plants_lazy, builtins.gbuffer_native);
    night::named(base, builtins.enabled && night::enabled())
}

mod night;

#[cfg(test)]
fn named_by(shaders: &[BuiltinNative], road_normals: bool, mesh_2ee0: bool) -> super::compiled::Name {
    named_with(shaders, road_normals, mesh_2ee0, true, true, true)
}

fn named_with(
    shaders: &[BuiltinNative],
    road_normals: bool,
    mesh_2ee0: bool,
    foliage_native: bool,
    plants_lazy: bool,
    gbuffer_native: bool,
) -> super::compiled::Name {
    use super::compiled::{NAMELESS, name};
    shaders
        .iter()
        .filter(|s| hash_allowed(s.hash, road_normals, mesh_2ee0, foliage_native, plants_lazy, gbuffer_native))
        .fold(name(NAMELESS, super::meshtrim::version()), |of, s| {
            let of = name(name(of, &s.hash.to_le_bytes()), &[s.stage as u8, u8::from(s.nvidia_only)]);
            name(name(of, s.expected_binds.as_bytes()), blake3::hash(s.dxil).as_bytes())
        })
}

/// A finished program.
#[derive(Clone)]
pub struct Program {
    pub code: Code,
    pub bindings: Arc<Bindings>,
}

#[path = "enhanced.rs"]
pub(super) mod enhanced;

#[path="overlays.rs"]
mod overlays;

pub struct Pack {
    layers: Vec<Pack>,
    overlays: std::collections::BTreeMap<(u64,Stage),usize>,
    enhanced: Option<Box<Pack>>,
    map: Arc<Map>,
    /// The programs of the two forms, by rising key.
    programs: Vec<Entry>,
    /// See [`Self::with_others`].
    others: Option<PathBuf>,
    builtins: Builtins,
}

impl Pack {
    /// Has Windows read all of the file, in order, while others go on. For whoever is about to look into every program: one by one, a hard disk
    /// takes ten times as long.
    pub fn read_ahead(&self) {
        let map = self.map.clone();
        let read = move || {
            let all = WIN32_MEMORY_RANGE_ENTRY { VirtualAddress: map.at.cast_mut().cast(), NumberOfBytes: map.len };
            // SAFETY: the view is there as long as this.
            if let Err(e) = unsafe { PrefetchVirtualMemory(GetCurrentProcess(), &[all], 0) } {
                tracing::debug!("the programs are read as they are needed: {e}");
            }
        };
        let _ = std::thread::Builder::new().name("pc-pack".into()).spawn(read);
    }

    pub fn open(path: &Path) -> Result<Self, String> {
        let map = Map::of(path)?;
        let programs = index(map.bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        let builtins = Builtins::new(BUILTIN_NATIVE, std::env::var("LARP_PC_NATIVE_SHADERS").ok().as_deref(), super::is_nvidia());
        let pack = Self { map: Arc::new(map), programs, others: None, builtins, enhanced: None, layers: Vec::new(), overlays: Default::default() };
        pack.audit_builtin_bindings();
        Ok(pack)
    }

    /// Checks every active embedded `BUILTIN_NATIVE` override present in `programs` at open time so any
    /// bindings digest mismatch is reported immediately rather than silently falling back at draw time.
    fn audit_builtin_bindings(&self) -> (u32, u32) {
        let b = &self.builtins;
        if !b.enabled {
            return (0, 0);
        }
        let (mut ok, mut refused) = (0u32, 0u32);
        for s in b.shaders {
            if (!s.nvidia_only || b.nvidia)
                && hash_allowed(s.hash, b.road_normals, b.mesh_2ee0, b.foliage_native, b.plants_lazy, b.gbuffer_native)
                && !theirs::wanted(s.hash)
                && (s.stage != Stage::Mesh || theirs::instead(s.hash))
                && let Some(entry) = self.entry((s.hash, s.stage, USUAL))
            {
                let digest = blake3::hash(self.binding_bytes(entry)).to_hex();
                if s.expected_binds == &digest[..16] {
                    ok += 1;
                } else {
                    refused += 1;
                    tracing::error!(
                        "PC renderer: pack startup audit: native shader {:016x} ({:?}) refused (expected {}, got {})",
                        s.hash,
                        s.stage,
                        s.expected_binds,
                        &digest[..16]
                    );
                }
            }
        }
        if refused > 0 {
            tracing::error!("PC renderer: native programs in pack: {ok} taken, {refused} refused by their bindings");
        } else {
            tracing::info!("PC renderer: native programs in pack: {ok} taken, 0 refused by their bindings");
        }
        (ok, refused)
    }

    fn cells(len: usize) -> Box<[OnceLock<Code>]> {
        std::iter::repeat_with(OnceLock::new).take(len).collect()
    }

    pub(super) fn stable(&self) -> bool {
        self.others.is_none()
    }

    /// Programs of a folder run in the place of the pack's, for tests: the code of `<hash>.<stage>.dxil`, with the bindings of the one it
    /// stands in for.
    pub(crate) fn with_others(self, folder: Option<PathBuf>) -> Self {
        Self { others: folder, ..self }
    }

    fn other(&self, hash: u64, stage: Stage, form: &str) -> Option<Code> {
        let file = self.others.as_ref()?.join(format!("{hash:016x}.{}{form}.dxil", name(stage).replace(' ', "-")));
        let map = Map::of(&file).ok()?;
        tracing::warn!(file = %file.display(), "PC renderer: a program of a folder runs in the place of the pack's");
        Some(Code(Source::Mapped { at: 0, len: map.len, map: Arc::new(map) }))
    }

    /// Whether it has a finished program `hash` of `stage`.
    pub(super) fn has(&self, hash: u64, stage: Stage) -> bool {
        self.entry((hash, stage, USUAL)).is_some()
    }

    fn entry(&self, key: (u64, Stage, u8)) -> Option<&Entry> {
        self.position(key).map(|i| &self.programs[i])
    }

    /// Both stages must be present and use the normal layout. Never override a shader mod.
    pub(super) fn hair_pair(&self) -> bool {
        self.stable() && [(STRANDS, Stage::Vertex), (HAIR_BLUR, Stage::Pixel)].into_iter().all(|(hash, stage)| {
            if theirs::wanted(hash) || self.overlay(hash, stage).is_some() { return false; }
            let Some(base) = self.entry((hash, stage, USUAL)) else { return false };
            let Some(fine) = self.entry((hash, stage, FINE_HAIR)) else { return false };
            fine.code > 0 && self.binding_bytes(base) == self.binding_bytes(fine) && self.read(fine).is_ok()
        })
    }

    fn position(&self, key: (u64, Stage, u8)) -> Option<usize> {
        self.programs.binary_search_by(|e| e.key().cmp(&key)).ok()
    }

    fn marked(&self, hash: u64, stage: Stage) -> bool {
        super::hdr_hooks::accepts(hash, stage) && self.entry((hash, stage, USUAL))
            .is_some_and(|e| self.read(e).as_ref().is_ok_and(|b| b.reno4))
    }

    /// Program `hash` of `stage`; none where the pack does not have it or its binding data does not read ([`Self::program`] says which).
    pub fn find(&self, hash: u64, stage: Stage) -> Option<Program> {
        self.program(hash, stage).ok()
    }

    /// [`Self::find`] with the reason.
    pub fn program(&self, hash: u64, stage: Stage) -> Result<Program, String> {
        let marked = self.marked(hash, stage);
        if !marked && stage == Stage::Compute && let Some(p) = &self.enhanced && let Some(e) = p.entry((hash, stage, USUAL)) {
            return Ok(Program { code: p.code(e), bindings: p.bindings(e)? });
        }
        if !marked && let Some((p,e))=self.overlay(hash,stage) {
            return Ok(Program{code:p.code(e),bindings:p.bindings(e)?});
        }
        if !marked && theirs::wanted(hash) && let Some(own) = self.second(hash, stage, TITLES) {
            return own;
        }
        let i = self.position((hash, stage, USUAL)).ok_or_else(|| format!("no finished {} program {hash:016x} in the pack", name(stage)))?;
        let entry = &self.programs[i];
        let bindings = self.bindings(entry)?;
        let code = self.cached(i).cloned().unwrap_or_else(|| self.usual_code(entry));
        Ok(Program { code, bindings })
    }

    /// Exactly the code program() would select, including title overrides and
    /// binding validation, without taking another reference to the map or bindings.
    pub(super) fn code_len(&self, hash: u64, stage: Stage) -> Option<usize> {
        let marked = self.marked(hash, stage);
        if !marked && stage == Stage::Compute && let Some(p) = &self.enhanced && let Some(e) = p.entry((hash, stage, USUAL)) {
            return Some(e.code);
        }
        if !marked && let Some((_,e))=self.overlay(hash,stage) {return Some(e.code)}
        if !marked && theirs::wanted(hash) && let Some(entry) = self.entry((hash, stage, TITLES)) {
            self.read(entry).as_ref().ok()?;
            return Some(entry.code);
        }
        let i = self.position((hash, stage, USUAL))?;
        let entry = &self.programs[i];
        self.read(entry).as_ref().ok()?;
        Some(self.cached(i).map_or_else(|| self.usual_code(entry).len(), |code| code.len()))
    }

    fn cached(&self, i: usize) -> Option<&Code> {
        if !self.stable() {
            return None;
        }
        let cells = self.builtins.usual.as_ref()?.get_or_init(|| Self::cells(self.programs.len()));
        Some(cells[i].get_or_init(|| self.usual_code(&self.programs[i])))
    }

    fn usual_code(&self, entry: &Entry) -> Code {
        // The marked code and its extra cbuffer must stay together. An old native
        // override would accept the layout but silently skip the LUT grade.
        if self.read(entry).as_ref().is_ok_and(|b| b.reno4) {
            return self.code(entry);
        }
        let (hash, stage) = (entry.hash, entry.stage);
        self.other(hash, stage, "")
            .or_else(|| self.builtins.builtin_native(hash, stage, self.binding_bytes(entry)))
            .or_else(|| self.native(hash, stage, NATIVE))
            .unwrap_or_else(|| {
                // Darner cd1ef4b and 637c992 (GPL-3.0-or-later). Keep swap files, form 83 and explicit exclusions ahead of these.
                let usual = self.code(entry);
                if hash == night::PASS && stage == Stage::Pixel && self.builtins.enabled && !theirs::wanted(hash)
                    && night::enabled() && night::compatible(self.binding_bytes(entry), &usual)
                {
                    tracing::info!("PC renderer: RDNA2 night shadow compensation {hash:016x}");
                    return Code(Source::Renewed(night::DXIL));
                }
                if self.builtins.enabled && stage == Stage::Compute && !theirs::wanted(hash)
                    && let Some(new) = super::renewed::of(hash, stage, &usual)
                {
                    return Code(Source::Renewed(new));
                }
                usual
            })
    }

    /// Ours for the place of the usual or the packed form, which binds and hands on what that does.
    fn native(&self, hash: u64, stage: Stage, form: u8) -> Option<Code> {
        self.entry((hash, stage, form)).filter(|_| theirs::instead(hash)).map(|e| self.code(e))
    }

    /// Program `hash` of `stage` in second form `form` ([`REFLECTIONS`] and on), with what that one binds, which may be other than what the usual
    /// form does. None where the pack has no such form, `Err` where its binding data does not read.
    pub fn second(&self, hash: u64, stage: Stage, form: u8) -> Option<Result<Program, String>> {
        if form == TITLES && self.marked(hash, stage) {
            return Some(self.program(hash, stage));
        }
        let form = match form {
            _ if SECOND.contains(&form) => form,
            PROVE_FIRST | PROVE_PIXEL => {
                if (form == PROVE_PIXEL) != matches!(stage, Stage::Pixel | Stage::Quad) {
                    return Some(self.program(hash, stage));
                }
                USUAL
            }
            _ => return None,
        };
        let entry = self.entry((hash, stage, form))?;
        Some(self.bindings(entry).map(|bindings| Program { code: self.code(entry), bindings }))
    }

    fn binding_bytes(&self, entry: &Entry) -> &[u8] {
        &self.map.bytes()[entry.at..entry.at + entry.bindings]
    }

    fn bindings(&self, entry: &Entry) -> Result<Arc<Bindings>, String> {
        let (hash, stage) = (entry.hash, entry.stage);
        self.read(entry).clone().map_err(|e| format!("{} program {hash:016x}: {e}", name(stage)))
    }

    fn read<'a>(&self, entry: &'a Entry) -> &'a Result<Arc<Bindings>, String> {
        let stage = entry.stage;
        entry.read.get_or_init(|| {
            let mut read = Bindings::read(self.binding_bytes(entry))?;
            if read.reno4 && !super::hdr_hooks::accepts(entry.hash, stage) {
                return Err("RenoDX constants on an unknown shader".into());
            }
            if (entry.hash, stage, entry.form) == (FOG_WHOLE, Stage::Compute, USUAL) && fog_targets_mended() && mend_fog_targets(&mut read) {
                tracing::info!("PC renderer: the pack is of an older Tequila, whose fog program {FOG_WHOLE:016x} wrote six of its pictures into each other's places: mended");
            }
            if (stage, entry.form) == (Stage::Compute, USUAL) {
                super::recorder::lamp_history::add_words(entry.hash, &mut read);
            }
            let of = if stage == Stage::Quad { Stage::Pixel } else { stage };
            if read.stage == of { Ok(Arc::new(read)) } else { Err(format!("its binding data is that of a {} program", name(read.stage))) }
        })
    }

    /// The code of a joined program: of `stage` `Mesh` under a key of [`super::joined`], of `Pixel` or `Quad` under the program's hash.
    /// What it reads stands with the usual form.
    pub fn joined(&self, key: u64, stage: Stage) -> Option<Code> {
        if self.overlay(key,stage).is_some(){return None}
        self.entry((key, stage, JOINED)).map(|e| self.code(e))
    }

    /// The code of program `hash` with its 16-bit values packed, where the pack has it so; what it reads stands with the usual form. (Of a folder:
    /// `<hash>.<stage>-packed.dxil`.) None where the title's own runs in the place of one of ours: only ours is there packed.
    pub fn packed(&self, hash: u64, stage: Stage) -> Option<Code> {
        if stage == Stage::Compute || self.marked(hash, stage) || self.overlay(hash,stage).is_some() || (theirs::wanted(hash) && self.entry((hash, stage, TITLES)).is_some()) {
            return None;
        }
        let ready = || self.native(hash, stage, NATIVE_PACKED).or_else(|| self.entry((hash, stage, PACKED)).map(|e| self.code(e)));
        self.other(hash, stage, "-packed").or_else(ready)
    }

    /// Darner a16566f and cd1ef4b (GPL-3.0-or-later). On refusal use the original behind a renewed program, or a plain
    /// alternate of the usual translation. Form 3 is also used for packed mesh/pixel pairs, never interchangeable here.
    pub(super) fn alternate(&self, hash: u64, stage: Stage, first: &Code) -> Option<Code> {
        match &first.0 {
            Source::Renewed(_) => {
                let usual = self.code(self.entry((hash, stage, USUAL))?);
                (*usual != **first).then_some(usual)
            }
            Source::Mapped { map, at, .. } if stage == Stage::Compute && Arc::ptr_eq(map, &self.map) => {
                let plain = self.entry((hash, stage, PLAIN))?;
                let usual = self.entry((hash, stage, USUAL))?;
                (*at == usual.at + usual.bindings && plain.bindings == 0 && plain.code != 0).then(|| self.code(plain))
            }
            _ => None,
        }
    }

    fn code(&self, entry: &Entry) -> Code {
        Code(Source::Mapped { map: self.map.clone(), at: entry.at + entry.bindings, len: entry.code })
    }

    /// The keys of its joined programs of `stage`, rising.
    #[cfg(test)]
    pub(crate) fn joined_keys(&self, stage: Stage) -> impl Iterator<Item = u64> + '_ {
        self.programs.iter().filter(move |e| e.form == JOINED && e.stage == stage).map(|e| e.hash)
    }

    /// Its second forms.
    pub(crate) fn seconds(&self) -> impl Iterator<Item = (u64, Stage, u8)> + '_ {
        self.programs.iter().filter(|e| SECOND.contains(&e.form)).map(|e| (e.hash, e.stage, e.form))
    }

    /// The programs it has in second form `form`.
    pub(super) fn of_form(&self, form: u8) -> impl Iterator<Item = (u64, Stage)> + '_ {
        self.programs.iter().filter(move |e| e.form == form).map(|e| (e.hash, e.stage))
    }

    /// The programs it has as they are.
    pub fn programs(&self) -> impl Iterator<Item = (u64, Stage)> + '_ {
        self.programs.iter().filter(|e| e.form == USUAL).map(|e| (e.hash, e.stage))
    }
}

/// The stage's name in a message.
pub(super) fn name(stage: Stage) -> &'static str {
    match stage {
        Stage::Quad => "quad mask pixel",
        Stage::Vertex => "vertex",
        Stage::Pixel => "pixel",
        Stage::Compute => "compute",
        Stage::Mesh => "mesh",
    }
}

/// `ReconstructRaymarchClassifiedFull`: it puts fog and clouds together from this frame's rays and those before, for the tiles that need all nine of its
/// pictures. The tiles beside them are `982f3cccd5c04294`'s, which writes into the same ones.
const FOG_WHOLE: u64 = 0xd997_8c76_c746_d809;
/// Where its outputs `u0` to `u8` go in the engine's table 1, as its own program has it.
const FOG_TARGETS: [u32; 9] = [17, 18, 19, 20, 21, 22, 23, 24, 25];
/// ... and as ours had it up to 0.7.1: the three pictures of light where what the air lets through belongs, and the other way round. The sky had
/// blocks with upright edges in it, the clouds in them gray (issue #91, found by Stervakim; #95 by Ememas07).
const FOG_TARGETS_BEFORE: [u32; 9] = [17, 21, 22, 20, 18, 19, 24, 23, 25];

/// `LARP_FOG_TARGETS=0`: such a pack is taken as it is.
fn fog_targets_mended() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| !std::env::var("LARP_FOG_TARGETS").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no")))
}

/// A pack is made anew after an update, but the player may play with the old one meanwhile, for as long as they like. So its one table that is known
/// to be wrong is put right as it is read. Any other is left alone. Whether it was that one.
fn mend_fog_targets(read: &mut Bindings) -> bool {
    let is_before = read.uavs.len() == FOG_TARGETS.len()
        && read.uavs.iter().zip(FOG_TARGETS_BEFORE).enumerate().all(|(i, ((register, view), entry))| usize::from(*register) == i && (view.slot, view.entry) == (1, entry));
    if is_before {
        read.uavs.iter_mut().zip(FOG_TARGETS).for_each(|((_, view), entry)| view.entry = entry);
    }
    is_before
}

/// The entries of the forms we use, sorted, every one inside the file and every code a container of its length.
fn index(file: &[u8]) -> Result<Vec<Entry>, String> {
    let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().expect("four bytes"));
    let u64_at = |at: usize| u64::from_le_bytes(file[at..at + 8].try_into().expect("eight bytes"));
    if file.len() < HEAD || !file.starts_with(TAG) {
        return Err("not a pack of programs".to_owned());
    }
    let count = u32_at(8) as usize;
    let data = HEAD + count * ENTRY;
    if data > file.len() {
        return Err(format!("a list of {count} programs in {} bytes", file.len()));
    }
    let mut out = Vec::with_capacity(count);
    for e in (HEAD..data).step_by(ENTRY) {
        let (hash, stage, form) = (u64_at(e), file[e + 8], file[e + 9]);
        let (code, at, bindings) = (u32_at(e + 12) as usize, u64_at(e + 16), u32_at(e + 48) as usize);
        let end = at.checked_add((bindings + code) as u64);
        if at < data as u64 || end.is_none_or(|end| end > file.len() as u64) {
            return Err(format!("program {hash:016x} lies outside the file"));
        }
        let Some(&stage) = STAGES.get(usize::from(stage)) else {
            return Err(format!("program {hash:016x} of stage number {stage}"));
        };
        if form == USUAL || form == JOINED || form == PACKED || SECOND.contains(&form) {
            out.push(Entry { hash, stage, form, at: at as usize, bindings, code, read: OnceLock::new() });
        }
    }
    // (Written in this order; what a search depends on is not taken on trust.)
    out.sort_by_key(Entry::key);
    match out.windows(2).find(|p| p[0].key().cmp(&p[1].key()) == Ordering::Equal) {
        Some(twice) => Err(format!("program {:016x} stands in it twice", twice[0].hash)),
        None => Ok(out),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::bindings::tests::{Data, MESH, PIXEL, VERTEX};
    use super::*;

    /// The pack of this PC, for the tests that go through all of it (another one: `TEQUILA_TEST_PACK=<file>`).
    pub(crate) fn real() -> PathBuf {
        std::env::var_os("TEQUILA_TEST_PACK").map_or_else(|| PathBuf::from(r"WORK\Larp\bin-htest\shader-replace\native.pack"), PathBuf::from)
    }

    /// A pack to write: hash, stage, form, binding data, code.
    pub(crate) fn written(programs: &[(u64, u8, u8, Vec<u8>, Vec<u8>)]) -> Vec<u8> {
        let mut at = (HEAD + ENTRY * programs.len()) as u64;
        let mut out = TAG.to_vec();
        out.extend((programs.len() as u32).to_le_bytes());
        out.extend([0; 4]);
        for (hash, stage, form, bindings, code) in programs {
            out.extend(hash.to_le_bytes());
            out.extend([*stage, *form, 0, 0]);
            out.extend((code.len() as u32).to_le_bytes());
            out.extend(at.to_le_bytes());
            out.extend([0xee; 24]);
            out.extend((bindings.len() as u32).to_le_bytes());
            out.extend([0; 4]);
            at += (bindings.len() + code.len()) as u64;
        }
        for (.., bindings, code) in programs {
            out.extend(bindings);
            out.extend(code);
        }
        out
    }

    /// A pack of these programs from a file of its own.
    pub(crate) fn pack(name: &str, programs: &[(u64, u8, u8, Vec<u8>, Vec<u8>)]) -> Pack {
        let dir = std::env::temp_dir().join("tequila_pc_render_test");
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{name}-{}.pack", std::process::id()));
        std::fs::write(&path, written(programs)).unwrap();
        let pack = Pack::open(&path).unwrap();
        // (Mapped, it cannot go: the next run of the test writes over it.)
        let _ = std::fs::remove_file(&path);
        pack
    }

    #[test]
    fn a_program_is_found_by_hash_and_stage_with_its_bindings() {
        let pixel = Data::of(PIXEL).with_words(3).written();
        let pack = pack(
            "found",
            &[
                (7, 0, 0, Data::of(PIXEL).with_words(6).written(), b"the quad one".to_vec()),
                (7, 2, 0, pixel, b"the pixel one".to_vec()),
                (7, 2, 1, vec![1], b"another form".to_vec()),
                (7, 2, 2, vec![], b"joined".to_vec()),
                (3, 4, 0, Data::of(MESH).written(), b"a mesh".to_vec()),
                (4, 1, 0, Data::of(PIXEL).written(), b"says pixel".to_vec()),
                (5, 1, 0, b"VSH5 and nonsense".to_vec(), b"x".to_vec()),
            ],
        );
        let found = pack.find(7, Stage::Pixel).unwrap();
        assert_eq!((&found.code[..], found.bindings.word_count()), (&b"the pixel one"[..], 4));
        assert_eq!(pack.find(7, Stage::Quad).unwrap().bindings.word_count(), 8);
        assert_eq!(&pack.find(3, Stage::Mesh).unwrap().code[..], b"a mesh");
        assert_eq!(&pack.joined(7, Stage::Pixel).unwrap()[..], b"joined");
        assert!(pack.joined(3, Stage::Mesh).is_none() && pack.find(3, Stage::Vertex).is_none());
        assert_eq!(pack.program(3, Stage::Vertex).err().unwrap(), "no finished vertex program 0000000000000003 in the pack");
        assert!(pack.program(4, Stage::Vertex).err().unwrap().contains("that of a pixel program"));
        assert!(pack.program(5, Stage::Vertex).err().unwrap().contains("digest"));
        assert_eq!(pack.programs().count(), 5);
        // Read once, the binding data is the same one for everybody; the code outlives the pack.
        assert!(Arc::ptr_eq(&found.bindings, &pack.find(7, Stage::Pixel).unwrap().bindings));
        drop(pack);
        assert_eq!(&found.code[..], b"the pixel one");
    }

    /// The packed froxel pass used four LDS stores and 32 reads without a barrier.
    /// A near silhouette must never supply the depth for its sky neighbour, even at
    /// the back of the volume. Exercise the production broadcast on an odd tile grid.
    #[test]
    fn fog_columns_keep_their_own_depth_at_every_slice() {
        use super::super::passes::{Is, Pass, texture, turn_batch};
        use super::super::testgpu::{Gpu, committed};
        use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R32_FLOAT};

        let Some(gpu) = Gpu::get() else { return };
        let mut waves = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
        // SAFETY: the supplied structure matches the queried feature.
        unsafe { gpu.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut waves).cast(), size_of_val(&waves) as u32) }.unwrap();
        if waves.WaveLaneCountMin > 32 || waves.WaveLaneCountMax < 32 {
            return;
        }
        let source = concat!(
            include_str!("../../../../../shaders/native/fog_column.hlsli"),
            r#"
            Texture2D<float4> depths : register(t0);
            RWTexture2D<float> seen : register(u0);
            [WaveSize(32)]
            [numthreads(32, 1, 1)]
            void main(uint3 group : SV_GroupID) {
                uint lane = WaveGetLaneIndex();
                uint2 tile;
                float depth = columnDepth(depths, group.xy, lane, tile);
                seen[uint2(tile.x, 8 * tile.y + (lane >> 2))] = depth;
            }"#
        );
        let Some(code) = super::super::pipelines::tests::compiled("cs_6_6", source) else { return };
        let device = &gpu.device;
        let format = DXGI_FORMAT_R32_FLOAT;
        let mut pass = Pass::new(device, &code, 1, 1, 1).unwrap();
        let input = texture(device, [41, 23], format).unwrap();
        let output = texture(device, [42, 24 * 8], format).unwrap();
        let bytes = 256 * 24 * 8;
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
        let depth = |x: usize, y: usize| {
            if x >= 41 || y >= 23 { 0.0f32 } else { (1 + 64 * y + x) as f32 * if (x ^ y) & 1 == 0 { 1024.0 } else { 0.01 } }
        };
        let rows: Vec<u8> = (0..64 * 23).flat_map(|i| depth(i % 64, i / 64).to_le_bytes()).collect();
        gpu.write_buffer(&buffer, 0, &rows);
        gpu.copy_rows(&input, &buffer, format, [41, 23], 256, true);
        gpu.run(|list| {
            use Is::{Home, Read, Written};
            turn_batch(list, &[(&input, Home, Read), (&output, Home, Written)]);
            pass.run(device, list, &[0], &[Some((&input, format))], &[(&output, format)], [21, 12]);
            turn_batch(list, &[(&input, Read, Home), (&output, Written, Home)]);
        });
        gpu.copy_rows(&output, &buffer, format, [42, 24 * 8], 256, false);
        let seen = gpu.read_buffer(&buffer, 0, bytes);
        for (row, data) in seen.chunks_exact(256).enumerate() {
            for x in 0..42 {
                assert_eq!(data[4 * x..4 * x + 4], depth(x, row / 8).to_le_bytes(), "tile {x}, {}, slice {}", row / 8, row % 8);
            }
        }
        assert!(gpu.complaints().is_empty());
    }

    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn fog_columns_use_the_matching_pack_layout_and_can_revert() {
        let mut pack = Pack::open(&real()).unwrap();
        let hash = 0xa3d1_a26a_d0c8_c2cd;
        let code = include_bytes!("../../shaders/native_overrides/a3d1a26ad0c8c2cd.compute.dxil");
        let fixed = pack.program(hash, Stage::Compute).unwrap();
        assert_eq!(&*fixed.code, code);
        pack.builtins = Builtins::new(BUILTIN_NATIVE, Some("0"), false);
        let original = pack.program(hash, Stage::Compute).unwrap();
        assert_ne!(&*original.code, code);
        assert_eq!(fixed.bindings, original.bindings);
    }

    /// The sky's blocks (issue #91): a pack of 0.7.1 is still played with after the update, until the new one is made.
    #[test]
    fn an_older_packs_fog_goes_into_its_own_pictures() {
        use super::super::bindings::tests::COMPUTE;
        let of = |entries: [u32; 9]| Data { uavs: (0..).zip(entries).map(|(u, entry)| [u, 1, entry, 2]).collect(), ..Data::of(COMPUTE) }.written();
        let entries = |pack: &Pack, hash, form| {
            let found = if form == USUAL { pack.program(hash, Stage::Compute) } else { pack.second(hash, Stage::Compute, form).unwrap() };
            found.unwrap().bindings.uavs.iter().map(|(_, view)| view.entry).collect::<Vec<_>>()
        };
        let ours = b"ours".to_vec();
        let old = pack("fog-old", &[(FOG_WHOLE, 3, USUAL, of(FOG_TARGETS_BEFORE), ours.clone()), (FOG_WHOLE, 3, REFLECTIONS, of(FOG_TARGETS_BEFORE), ours.clone()), (7, 3, USUAL, of(FOG_TARGETS_BEFORE), ours.clone())]);
        assert_eq!(entries(&old, FOG_WHOLE, USUAL), FOG_TARGETS);
        // Nothing else of the program changes, and no other program or form.
        let mut plain = Bindings::read(&of(FOG_TARGETS)).unwrap();
        assert_eq!(*old.program(FOG_WHOLE, Stage::Compute).unwrap().bindings, plain);
        assert_eq!((entries(&old, FOG_WHOLE, REFLECTIONS), entries(&old, 7, USUAL)), (FOG_TARGETS_BEFORE.to_vec(), FOG_TARGETS_BEFORE.to_vec()));
        // One that is right, or wrong in another way, stays as it is.
        assert!(!mend_fog_targets(&mut plain));
        assert_eq!(entries(&pack("fog-new", &[(FOG_WHOLE, 3, USUAL, of(FOG_TARGETS), ours)]), FOG_WHOLE, USUAL), FOG_TARGETS);
        let mut other = Bindings::read(&of([17, 21, 22, 20, 18, 19, 23, 24, 25])).unwrap();
        assert!(!mend_fog_targets(&mut other) && other.uavs[1].1.entry == 21);
    }

    #[test]
    fn renewed_programs_respect_the_shader_switch_and_can_return_to_the_pack() {
        use super::super::bindings::tests::COMPUTE;
        let hash = 0x0e90_505e_ff27_4aa4;
        let new = include_bytes!("../../shaders/programs/0e90505eff274aa4.dxil");
        let mut old = new.to_vec();
        old[4] ^= 1; // same declarations, another digest
        let mut pack = pack("renewed", &[(hash, 3, USUAL, Data::of(COMPUTE).written(), old.clone())]);
        pack.builtins = Builtins::new(BUILTIN_NATIVE, None, false);
        let code = pack.program(hash, Stage::Compute).unwrap().code;
        assert_eq!(&*code, new);
        assert_eq!(&*pack.alternate(hash, Stage::Compute, &code).unwrap(), &old);
        pack.builtins = Builtins::new(BUILTIN_NATIVE, Some("0"), true);
        let code = pack.program(hash, Stage::Compute).unwrap().code;
        assert_eq!(&*code, &old);
        assert!(pack.alternate(hash, Stage::Compute, &code).is_none());
    }

    /// A preparation counts for the programs it was made with ([`super::super::prepare`]).
    #[test]
    fn other_programs_of_ours_have_another_name() {
        let all = named_by(BUILTIN_NATIVE, true, true);
        let default = Builtins::new(BUILTIN_NATIVE, None, false);
        assert_eq!(ours(), named_by(BUILTIN_NATIVE, default.road_normals, default.mesh_2ee0));
        assert_ne!(all, named_by(BUILTIN_NATIVE, false, true));
        assert_ne!(all, named_by(BUILTIN_NATIVE, true, false));
        assert_ne!(all, named_by(&BUILTIN_NATIVE[1..], true, true));
        assert_ne!(all, named_by(&[], true, true));
        let one = |dxil: &'static [u8], hash| [BuiltinNative { hash, stage: Stage::Compute, expected_binds: "0", nvidia_only: false, dxil }];
        assert_ne!(named_by(&one(b"a", 1), true, false), named_by(&one(b"b", 1), true, false));
        assert_ne!(named_by(&one(b"a", 1), true, false), named_by(&one(b"a", 2), true, false));
    }

    #[test]
    fn mesh_2ee0_override_is_disabled_by_default_and_opt_in() {
        const SYNTH: [BuiltinNative; 1] = [BuiltinNative {
            hash: MESH_2EE0,
            stage: Stage::Mesh,
            expected_binds: "af1349b9f5f9a1a6", // blake3::hash(b"")
            nvidia_only: false,
            dxil: include_bytes!("../../shaders/native_overrides/2ee026ab4e20bbd5.mesh.dxil"),
        }];
        let mut builtins = Builtins::new(&SYNTH, None, false);
        assert!(!builtins.mesh_2ee0);
        assert!(builtins.builtin_native(MESH_2EE0, Stage::Mesh, b"").is_none());
        builtins.mesh_2ee0 = true;
        let code = builtins.builtin_native(MESH_2EE0, Stage::Mesh, b"").expect("2ee0 override should load when opted in");
        assert_eq!(&*code, SYNTH[0].dxil);
        assert_ne!(named_by(BUILTIN_NATIVE, true, false), named_by(BUILTIN_NATIVE, true, true));
        for yes in ["1", "on", "true", "yes", " TRUE "] {
            assert!(opt_in(Some(yes)), "{yes}");
        }
        for no in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("no")] {
            assert!(!opt_in(no), "{no:?}");
        }
    }

    #[test]
    fn fine_hair_requires_both_programs_and_matching_bindings() {
        let vs = Data::of(VERTEX).written();
        let ps = Data::of(PIXEL).with_words(3).written();
        let mut entries = vec![
            (STRANDS, 1, USUAL, vs.clone(), vec![1]),
            (STRANDS, 1, FINE_HAIR, vs, vec![2]),
            (HAIR_BLUR, 2, USUAL, ps.clone(), vec![3]),
        ];
        assert!(!pack("hair-one", &entries).hair_pair());
        entries.push((HAIR_BLUR, 2, FINE_HAIR, ps, vec![4]));
        let complete = pack("hair-both", &entries);
        assert!(complete.hair_pair());
        assert_eq!(&complete.program(STRANDS, Stage::Vertex).unwrap().code[..], &[1]);
        assert!(!complete.with_others(Some(PathBuf::from("swap"))).hair_pair());
        entries[3].3 = Data::of(PIXEL).with_words(4).written();
        assert!(!pack("hair-mismatch", &entries).hair_pair());
    }

    #[test]
    fn a_second_form_has_bindings_of_its_own() {
        let words = |n| Data::of(PIXEL).with_words(n).written();
        let programs = [(7, 2, 0, words(3), b"usual".to_vec()), (7, 2, 16, vec![], b"skipped".to_vec()), (7, 2, REFLECTIONS, words(6), b"raw".to_vec())];
        let pack = pack("second", &programs);
        let raw = pack.second(7, Stage::Pixel, REFLECTIONS).unwrap().unwrap();
        assert_eq!((&raw.code[..], raw.bindings.word_count()), (&b"raw"[..], 8));
        assert_eq!((&pack.find(7, Stage::Pixel).unwrap().code[..], pack.programs().count(), pack.seconds().count()), (&b"usual"[..], 1, 1));
        assert!([USUAL, 16, TITLES].iter().all(|&form| pack.second(7, Stage::Pixel, form).is_none()));
    }

    #[test]
    fn a_packed_form_stands_beside_the_usual_one() {
        let words = Data::of(PIXEL).with_words(3).written();
        let pack = pack("packed", &[(7, 2, USUAL, words.clone(), b"usual".to_vec()), (7, 2, PACKED, vec![], b"packed".to_vec()), (8, 2, USUAL, words, b"usual".to_vec())]);
        assert_eq!((&pack.find(7, Stage::Pixel).unwrap().code[..], &pack.packed(7, Stage::Pixel).unwrap()[..]), (&b"usual"[..], &b"packed"[..]));
        assert!(pack.alternate(7, Stage::Pixel, &pack.program(7, Stage::Pixel).unwrap().code).is_none());
        assert!(pack.packed(8, Stage::Pixel).is_none() && pack.packed(7, Stage::Quad).is_none());
        assert_eq!((pack.programs().count(), pack.seconds().count()), (2, 0));
    }

    #[test]
    fn ours_in_the_terms_of_the_titles_runs_in_its_place() {
        let words = |n| Data::of(MESH).with_words(n).written();
        let of = |form, code: &[u8]| (7, 4, form, if form == PACKED { vec![] } else { words(3) }, code.to_vec());
        let pack = pack("native", &[of(USUAL, b"title's"), of(PACKED, b"title's, packed"), of(NATIVE, b"ours"), of(NATIVE_PACKED, b"ours, packed"), (8, 4, USUAL, words(3), b"title's".to_vec())]);
        // (The switches are unset here: `theirs`.)
        let found = pack.program(7, Stage::Mesh).unwrap();
        assert_eq!((&found.code[..], found.bindings.word_count()), (&b"ours"[..], 4));
        assert_eq!((&pack.packed(7, Stage::Mesh).unwrap()[..], &pack.program(8, Stage::Mesh).unwrap().code[..]), (&b"ours, packed"[..], &b"title's"[..]));
        assert_eq!((pack.programs().count(), pack.seconds().count(), pack.of_form(NATIVE).count()), (2, 2, 1));
    }

    // Real bytecode as an opaque payload. These synthetic pack entries are never submitted to a device.
    const BUILTIN: BuiltinNative = BuiltinNative {
        hash: 7,
        stage: Stage::Pixel,
        expected_binds: "19cb132d3ca348f9", // Data::of(PIXEL).with_words(3).written()
        nvidia_only: false,
        dxil: include_bytes!("../../shaders/screen_texel.dxil"),
    };

    fn with_builtin(name: &str) -> Pack {
        let words = || Data::of(PIXEL).with_words(3).written();
        let mut pack = pack(
            name,
            &[
                (7, 2, USUAL, words(), b"usual".to_vec()),
                (7, 2, NATIVE, vec![], b"form 83".to_vec()),
                (7, 0, USUAL, words(), b"quad".to_vec()),
                (8, 2, USUAL, words(), b"other hash".to_vec()),
            ],
        );
        pack.builtins = Builtins::new(&[BUILTIN], None, false);
        pack
    }

    #[test]
    fn cached_lengths_follow_the_selected_program_without_retaining_more_references() {
        let mut pack = with_builtin("cached-length");
        pack.builtins.usual = Some(OnceLock::new());
        for (hash, stage) in [(7, Stage::Pixel), (7, Stage::Quad), (8, Stage::Pixel), (8, Stage::Mesh)] {
            let expected = pack.find(hash, stage).map(|p| p.code.len());
            let before = Arc::strong_count(&pack.map);
            assert_eq!(pack.code_len(hash, stage), expected);
            assert_eq!(Arc::strong_count(&pack.map), before);
        }
        assert_eq!(pack.code_len(7, Stage::Pixel), Some(BUILTIN.dxil.len()));
        assert_eq!(pack.builtins.usual.unwrap().get().unwrap().iter().filter(|c| c.get().is_some()).count(), 3);
    }

    #[test]
    fn builtin_beats_form_83_and_keeps_the_usual_bindings() {
        let pack = with_builtin("builtin");
        let entry = pack.entry((7, Stage::Pixel, USUAL)).unwrap();
        let usual = pack.bindings(entry).unwrap();
        let embedded = pack.builtins.shaders[0].dxil;
        let found = pack.program(7, Stage::Pixel).unwrap();
        assert!(Arc::ptr_eq(&usual, &found.bindings));
        assert_eq!(found.bindings.word_count(), 4);
        assert_eq!(&*pack.program(7, Stage::Quad).unwrap().code, b"quad");
        assert_eq!(&*pack.program(8, Stage::Pixel).unwrap().code, b"other hash");
        drop(pack);
        assert!(std::ptr::eq(&*found.code, embedded));
    }

    #[test]
    fn render_swap_beats_a_matching_builtin() {
        let folder = std::env::temp_dir().join(format!("tequila_pc_render_swap_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("0000000000000007.pixel.dxil");
        let swap = include_bytes!("../../shaders/screen_pane.dxil");
        std::fs::write(&file, swap).unwrap();
        let pack = with_builtin("builtin-swap").with_others(Some(folder.clone()));
        let found = pack.program(7, Stage::Pixel).unwrap();
        assert_eq!(&*found.code, swap);
        assert_eq!(found.bindings.word_count(), 4);
        drop(found);
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(folder).unwrap();
        assert_eq!(&*pack.program(7, Stage::Pixel).unwrap().code, BUILTIN.dxil);
    }

    #[test]
    fn native_shader_switch_and_vendor_guard_only_gate_builtins() {
        let mut pack = with_builtin("builtin-switch");
        let nvidia = &[BuiltinNative { nvidia_only: true, ..BUILTIN }];
        for (setting, vendor, expected) in [
            (None, true, BUILTIN.dxil),
            (Some("1"), true, BUILTIN.dxil),
            (Some("0"), true, &b"form 83"[..]),
            (Some("1"), false, b"form 83"),
        ] {
            pack.builtins = Builtins::new(nvidia, setting, vendor);
            assert_eq!(&*pack.program(7, Stage::Pixel).unwrap().code, expected);
        }
    }

    #[test]
    fn builtin_requires_the_digest_of_every_binding_byte() {
        let mut native = with_builtin("builtin-wrong-digest");
        native.builtins = Builtins::new(&[BuiltinNative { expected_binds: "19cb132d3ca348f0", ..BUILTIN }], None, true);
        assert_eq!(&*native.program(7, Stage::Pixel).unwrap().code, b"form 83");

        let mut changed = Data::of(PIXEL).with_words(3).written();
        // Change only the trailer, which is not part of the parsed Bindings.
        *changed.last_mut().unwrap() ^= 1;
        let mut pack = pack("builtin-mismatch", &[(7, 2, USUAL, changed, b"usual".to_vec())]);
        pack.builtins = Builtins::new(&[BUILTIN], Some("1"), true);
        let found = pack.program(7, Stage::Pixel).unwrap();
        assert_eq!((&*found.code, found.bindings.word_count()), (&b"usual"[..], 4));
    }

    #[test]
    fn a_program_of_a_folder_runs_in_the_place_of_the_packs() {
        let folder = std::env::temp_dir().join(format!("tequila_pc_render_others_{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let code = b"another program of the same bindings";
        std::fs::write(folder.join("0000000000000007.quad-mask-pixel.dxil"), code).unwrap();
        let words = |n| Data::of(PIXEL).with_words(n).written();
        let programs = [(7, 0, 0, words(6), b"the quad one".to_vec()), (7, 2, 0, words(3), b"the pixel one".to_vec())];
        let pack = pack("others", &programs).with_others(Some(folder.clone()));
        let quad = pack.find(7, Stage::Quad).unwrap();
        assert_eq!((&quad.code[..], quad.bindings.word_count()), (&code[..], 8));
        assert_eq!(&pack.find(7, Stage::Pixel).unwrap().code[..], b"the pixel one");
        drop((quad, pack));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn a_file_that_is_no_pack_is_refused() {
        let good = written(&[(1, 2, 0, vec![1, 2], vec![3])]);
        assert_eq!(index(&good).unwrap().len(), 1);
        for n in 0..good.len() {
            assert!(index(&good[..n]).is_err(), "cut at {n}");
        }
        let mut huge = good.clone();
        huge[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(index(&huge).err().unwrap().contains("4294967295 programs"));
        let mut far = good.clone();
        far[HEAD + 16..HEAD + 24].copy_from_slice(&u64::MAX.to_le_bytes());
        assert!(index(&far).err().unwrap().contains("outside"));
        let mut stage = good;
        stage[HEAD + 8] = 5;
        assert!(index(&stage).err().unwrap().contains("stage number 5"));
        assert!(index(&written(&[(1, 2, 0, vec![], vec![]), (1, 2, 0, vec![], vec![])])).err().unwrap().contains("twice"));
        assert!(Pack::open(Path::new(r"C:\there is no such pack")).is_err());
    }

    /// The order the file is written in is not what the search depends on.
    #[test]
    fn a_pack_in_another_order_is_searched_as_well() {
        let programs: Vec<_> = [9u64, 2, 5, 7, 1].iter().map(|&h| (h, 1, 0, Data::of(VERTEX).written(), h.to_le_bytes().to_vec())).collect();
        let pack = pack("order", &programs);
        for h in [9u64, 2, 5, 7, 1] {
            assert_eq!(&pack.find(h, Stage::Vertex).unwrap().code[..], h.to_le_bytes());
        }
    }

    #[test]
    #[ignore = "needs a Native pack with the concrete road material"]
    fn road_overrides_match_the_pack_and_roll_back_together() {
        let mut pack = Pack::open(&real()).unwrap();
        for enabled in [true, false] {
            pack.builtins = Builtins::new(BUILTIN_NATIVE, None, false);
            pack.builtins.road_normals = enabled;
            for stage in [Stage::Pixel, Stage::Quad] {
                let entry = pack.entry((ROAD, stage, USUAL)).unwrap();
                let shader = BUILTIN_NATIVE.iter().find(|s| s.hash == ROAD && s.stage == stage).unwrap();
                let found = pack.program(ROAD, stage).unwrap();
                assert_eq!(matches!(found.code.0, Source::Embedded(_)), enabled);
                let packed = pack.code(entry);
                assert!(&*found.code == if enabled { shader.dxil } else { &packed[..] });
            }
        }
    }

    #[test]
    fn road_normal_gradients_on_gpu() {
        use super::super::{passes, pipelines::tests::compiled, testgpu::{Gpu, committed}};
        use windows::Win32::Graphics::{Direct3D12::*, Dxgi::Common::DXGI_FORMAT_R8G8B8A8_UNORM};

        // One quad alternates UV sets. The sharp sampler should undo 1.5
        // levels of bias, while neutral and soft filtering stay unchanged.
        let source = concat!(include_str!("../../../../../shaders/native/road_normals.hlsli"), r#"
            Texture2D<float4> tex : register(t0);
            RWStructuredBuffer<float4> result : register(u0);
            SamplerState sharp : register(s0), neutral : register(s1), soft : register(s2);
            [RootSignature("DescriptorTable(SRV(t0)), UAV(u0), "
                           "StaticSampler(s0, filter=FILTER_ANISOTROPIC, mipLODBias=-1.5), "
                           "StaticSampler(s1, filter=FILTER_MIN_MAG_MIP_LINEAR), "
                           "StaticSampler(s2, filter=FILTER_MIN_MAG_MIP_LINEAR, mipLODBias=0.5)")]
            [numthreads(2,2,1)]
            void main(uint3 id : SV_DispatchThreadID, uint lane : SV_GroupIndex) {
                uint2 size;
                tex.GetDimensions(size.x, size.y);
                float scale = roadNormalScale(tex, sharp, size, id.xy);
                float4 a = roadGradients(id.xy * float2(1,2), scale);
                float4 b = roadGradients(id.yx * float2(3,4), scale);
                result[lane] = id.x ? a : b;
                result[4 + lane] = float4(scale, roadNormalScale(tex, neutral, size, id.xy),
                                          roadNormalScale(tex, soft, size, id.xy), 0);
            }
        "#);
        let (Some(gpu), Some(code)) = (Gpu::get(), compiled("cs_6_6", source)) else {
            assert!(std::env::var("TEQUILA_D3D_DEBUG").as_deref() != Ok("1"), "road test requires D3D12 and DXC");
            return;
        };
        let device = &gpu.device;
        let tex = passes::texture(device, [64, 32], DXGI_FORMAT_R8G8B8A8_UNORM).unwrap();
        let output = committed(device, D3D12_HEAP_TYPE_DEFAULT, 128, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
        // SAFETY: the shader carries its own signature. Both resources and the heap outlive the dispatch.
        unsafe {
            let signature: ID3D12RootSignature = device.CreateRootSignature(0, &code).unwrap();
            let pipeline: ID3D12PipelineState = device.CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            }).unwrap();
            let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                NumDescriptors: 1, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, ..Default::default()
            }).unwrap();
            device.CreateShaderResourceView(&tex, None, heap.GetCPUDescriptorHandleForHeapStart());
            gpu.run(|list| {
                list.SetComputeRootSignature(&signature);
                list.SetPipelineState(&pipeline);
                list.SetDescriptorHeaps(&[Some(heap.clone())]);
                list.SetComputeRootDescriptorTable(0, heap.GetGPUDescriptorHandleForHeapStart());
                list.SetComputeRootUnorderedAccessView(1, output.GetGPUVirtualAddress());
                list.Dispatch(1, 1, 1);
            });
        }
        let bytes = gpu.read_buffer(&output, 0, 128);
        let got: Vec<_> = bytes.chunks_exact(4).map(|w| f32::from_le_bytes(w.try_into().unwrap())).collect();
        let scale = 1.5f32.exp2();
        for (i, values) in got.chunks_exact(4).enumerate() {
            let expected = match i {
                0 | 2 => [0.0, 4.0 * scale, 3.0 * scale, 0.0],
                1 | 3 => [scale, 0.0, 0.0, 2.0 * scale],
                _ => [scale, 1.0, 1.0, 0.0],
            };
            assert!(values.iter().zip(expected).all(|(a, b)| (a - b).abs() < 0.01), "row {i}: {got:?}");
        }
        let complaints = gpu.complaints();
        assert!(complaints.is_empty(), "{complaints:?}");
    }

    /// (a) Every program of the real pack reads, as a program of its stage, and its code is one whole container.
    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn every_finished_program_reads() {
        let began = std::time::Instant::now();
        let pack = Pack::open(&real()).unwrap();
        let opened = began.elapsed();
        let mut count = std::collections::BTreeMap::new();
        let mut refused = Vec::new();
        for (hash, stage) in pack.programs() {
            match pack.program(hash, stage) {
                Ok(p) => {
                    let len = u32::from_le_bytes(p.code[24..28].try_into().unwrap()) as usize;
                    assert!(p.code.starts_with(b"DXBC") && len == p.code.len(), "{hash:016x}");
                    *count.entry(stage).or_insert(0) += 1;
                }
                Err(e) => refused.push(e),
            }
        }
        for (hash, stage, form) in pack.seconds() {
            match pack.second(hash, stage, form).unwrap() {
                Ok(p) => {
                    assert!(super::super::rootsig::build(&[(stage, &p.bindings)], false).is_ok(), "{hash:016x}, form {form}");
                    println!("second form {form}: {hash:016x} {}, {} bytes", name(stage), p.code.len());
                }
                Err(e) => refused.push(format!("form {form}: {e}")),
            }
        }
        println!("opened in {opened:?}, all read after {:?}: {count:?}; refused: {refused:?}", began.elapsed());
        assert!(refused.is_empty());
        assert_eq!(count.values().sum::<usize>(), pack.programs().count());
    }

    #[test]
    fn gis_native_switches_gate_and_rename_builtins_without_duplicates() {
        let mut seen = std::collections::HashSet::new();
        for s in BUILTIN_NATIVE {
            assert!(seen.insert((s.hash, s.stage)), "duplicate BUILTIN_NATIVE entry {:016x} {:?}", s.hash, s.stage);
            let len = u32::from_le_bytes(s.dxil[24..28].try_into().unwrap()) as usize;
            assert!(s.dxil.starts_with(b"DXBC") && len == s.dxil.len(), "{:016x} {:?}", s.hash, s.stage);
            assert!(s.dxil[4..20].iter().any(|&b| b != 0), "unsigned DXBC {:016x}", s.hash);
        }

        for h in FOLIAGE_NATIVE {
            assert!(hash_allowed(h, true, false, true, true, true));
            assert!(!hash_allowed(h, true, false, false, true, true));
        }
        for h in PLANTS_LAZY {
            assert!(hash_allowed(h, true, false, true, true, true));
            assert!(!hash_allowed(h, true, false, true, false, true));
        }
        for h in GBUFFER_NATIVE {
            assert!(hash_allowed(h, true, false, true, true, true));
            assert!(!hash_allowed(h, true, false, true, true, false));
        }

        let all = named_with(BUILTIN_NATIVE, true, false, true, true, true);
        assert_ne!(all, named_with(BUILTIN_NATIVE, true, false, false, true, true));
        assert_ne!(all, named_with(BUILTIN_NATIVE, true, false, true, false, true));
        assert_ne!(all, named_with(BUILTIN_NATIVE, true, false, true, true, false));
    }

    #[test]
    fn builtin_native_bindings_match_real_pack_when_present() {
        let Some(path) = std::env::var_os("TEQUILA_TEST_PACK").map(PathBuf::from).filter(|p| p.is_file()) else {
            return;
        };
        let mut pack = Pack::open(&path).unwrap();
        for nvidia in [true, false] {
            pack.builtins = Builtins::new(BUILTIN_NATIVE, None, nvidia);
            let (ok, refused) = pack.audit_builtin_bindings();
            assert_eq!(refused, 0, "nvidia={nvidia}: {refused} refused by their bindings ({ok} taken)");
            assert!(ok > 0, "nvidia={nvidia}: expected embedded native shaders to match pack");
        }
        // Verify foliage, lazy-wind plants, and G-buffer overrides load embedded and respect rollback switches.
        pack.builtins = Builtins::new(BUILTIN_NATIVE, None, true);
        for h in FOLIAGE_NATIVE {
            let entry = pack.entry((h, Stage::Mesh, USUAL)).expect("foliage mesh in pack");
            let found = pack.program(h, Stage::Mesh).unwrap();
            assert!(matches!(found.code.0, Source::Embedded(_)), "{h:016x} should load embedded");
            assert_eq!(&blake3::hash(pack.binding_bytes(entry)).to_hex()[..16], BUILTIN_NATIVE.iter().find(|s| s.hash == h && s.stage == Stage::Mesh).unwrap().expected_binds);
        }
        pack.builtins.foliage_native = false;
        for h in FOLIAGE_NATIVE {
            assert!(!matches!(pack.program(h, Stage::Mesh).unwrap().code.0, Source::Embedded(_)), "{h:016x} should roll back");
        }

        pack.builtins = Builtins::new(BUILTIN_NATIVE, None, true);
        for h in PLANTS_LAZY {
            let found = pack.program(h, Stage::Mesh).unwrap();
            assert!(matches!(found.code.0, Source::Embedded(_)), "{h:016x} should load embedded");
        }
        pack.builtins.plants_lazy = false;
        for h in PLANTS_LAZY {
            assert!(!matches!(pack.program(h, Stage::Mesh).unwrap().code.0, Source::Embedded(_)), "{h:016x} should roll back");
        }

        pack.builtins = Builtins::new(BUILTIN_NATIVE, None, true);
        for s in BUILTIN_NATIVE.iter().filter(|s| GBUFFER_NATIVE.contains(&s.hash)) {
            let found = pack.program(s.hash, s.stage).unwrap();
            assert!(matches!(found.code.0, Source::Embedded(_)), "{:016x} {:?} should load embedded", s.hash, s.stage);
        }
        pack.builtins.gbuffer_native = false;
        for s in BUILTIN_NATIVE.iter().filter(|s| GBUFFER_NATIVE.contains(&s.hash)) {
            assert!(!matches!(pack.program(s.hash, s.stage).unwrap().code.0, Source::Embedded(_)), "{:016x} {:?} should roll back", s.hash, s.stage);
        }
    }
}
