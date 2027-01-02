//! Our own compiled shaders in place of the translator's output, chosen by
//! the title program's hash (the binding contract: `shaders/replace/README.md`).
//!
//! `LARP_SHADER_REPLACE=0` (or `off`) turns every replacement off ([`open`]
//! then reads no folder) unless a folder of that name exists.
//!
//! `LARP_SHADER_REPLACE_SKIP=<hex>,<hex>,...` skips individual replacement
//! shader hashes at runtime (leaving their translation in place).
//! `LARP_STEADY_SHADOW_EDGES=0` skips those that steady the edge of the sun's shadow.
//!
//! Ordered, consecutive `.tsrvs` registers starting at t0 can share one root
//! table when opted in via `LARP_REPLACE_TSRV_BUNDLE=1` (default off).
//!
//! The folder ([`folder`]) is `LARP_SHADER_REPLACE=<folder>` when that is
//! set, else the first that exists of `shader-replace` in the executable's
//! folder (a distribution's layout) and `..\..\shader-replace` from it (the
//! build tree: the executable is `target\<target>\<profile>\vodka.exe`,
//! and the build compiles the replacements into `target\shader-replace`).
//! `larp run` and `translate` stop at their start, with the folders
//! they looked for, when none is found or it cannot be read ([`open`]):
//! the programs the layer runs are those with their replacements.
//!
//! The folder holds `<hash>.<stage>.dxil`: the 16 hex digits the layer
//! prints for a program, and `vertex`, `pixel`, `compute` or `mesh`. Only
//! the code is replaced: the translation still runs (or comes from the
//! shader cache, which therefore never holds a replacement) and its
//! [`HostShader`] is kept, its `dxil` swapped for the file's bytes. So a
//! replacement binds a subset of what the translation binds; that is
//! checked against the container's `PSV0` at the program's first use.
//!
//! The folder is read once per process, at [`open`]; every file is checked
//! then and a file that is not a usable container is refused with one
//! line. A refused file, or a replacement whose bindings the host does not
//! declare, leaves the translation in place.
//!
//! Beside a container, `<hash>.<stage>.views` declares the structure views
//! the replacement traces with ray queries ([`View`]): what the translation
//! of a program in `sites::TABLE` declares when its walk is substituted, for
//! a program whose walk is not. [`apply`] adds them to the translation's
//! interface. A view declared with `positions` also has its top level's
//! instance array and the pool of the triangles' positions (`crate::rt`) and
//! the counters (`u252`) bound, for the replacement's position reads. A
//! `heap` line says the replacement also traces structures it picks from the
//! view heap by index, which the layer shows in their slots (`crate::rt`
//! "heap slots").
//!
//! A program that does not translate has no interface to take. Its
//! replacement comes with `<hash>.<stage>.interface` ([`Interface`]): the
//! interface is made from the console's layout and that file
//! ([`without_translation`]).

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

use larp_shader::emit::sites::{RTAS_VIEWS, SLOT_RT_COUNTS, SLOT_RTAS, USER_RTAS, is_rtas_slot};
use larp_shader::emit::{
    HostShader, ROOT_CBV_SPACE, SAMPLER_SPACE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, StaticSampler, USER_DATA_SPACE,
    USER_GROUP_BASE, UserData,
};
use larp_shader::{Container, DxilProgram, FourCC, HwStage, NativeProgram, ResourceType, RootType, ShaderKind};

use crate::raw_shadows::Group;

/// The stages a replacement can be for, as the layer names them.
const STAGES: [(&str, ShaderKind); 4] = [
    ("vertex", ShaderKind::Vertex),
    ("pixel", ShaderKind::Pixel),
    ("compute", ShaderKind::Compute),
    ("mesh", ShaderKind::Mesh),
];

/// The layer's name of a translated program's stage.
pub fn stage_name(stage: HwStage) -> Option<&'static str> {
    match stage {
        HwStage::Vs => Some("vertex"),
        HwStage::Ps => Some("pixel"),
        HwStage::Cs => Some("compute"),
        HwStage::Ms => Some("mesh"),
        _ => None,
    }
}

/// A resource bound by register, as `PSV0` lists it.
#[derive(Debug, Clone, Copy)]
struct Binding {
    /// PSV resource type: 1 sampler, 2 CBV, 3 to 5 SRV (typed, raw,
    /// structured), 6 to 9 UAV (the same, and structured with a counter).
    kind: u32,
    space: u32,
    lower: u32,
    upper: u32,
    /// DXIL resource kind (dimension), present in PSV0 version 1 and later.
    resource_kind: Option<u32>,
}

/// DXIL's resource kind of a `RaytracingAccelerationStructure`.
const KIND_STRUCTURE: u32 = 16;

impl Binding {
    fn structure(&self) -> bool {
        self.resource_kind == Some(KIND_STRUCTURE)
    }

    /// The low seven bits of a sidecar shape use DXIL ResourceKind values.
    /// PSV0 does not encode the unsigned-view flag. Older records without a
    /// dimension can only establish the raw/typed distinction: a raw SRV (PSV
    /// type 4) or raw UAV (7, `RWByteAddressBuffer`) is shape 11 and only it.
    fn matches_shape(&self, shape: u8) -> bool {
        let dimension = shape & 0x7f;
        matches!(self.kind, 4 | 7) == (dimension == 11)
            && self.resource_kind.is_none_or(|k| k == u32::from(dimension))
    }
}

/// A structure view a replacement declares: the host top level bound at
/// `t<SLOT_RTAS + k> space1` is the one the title's view names that begins
/// at dword `dword` of the descriptor table at root parameter `slot`, as the
/// translation of a substituted walk declares it (`emit::sites`: root SRV
/// `SLOT_RTAS + k` and a user-data dword of kind `USER_RTAS + k` naming the
/// table and dword, which the shader does not read).
///
/// With `positions` (the word after the dword): also the root UAVs
/// `u<SLOT_INSTANCES + k> space1`, the instance array of that top level,
/// `u<SLOT_POOL> space1`, the pool of the bottom levels' copies of their
/// triangles' positions, and `u<SLOT_RT_COUNTS> space1`, the counters the
/// replacement adds to (`crate::rt::POSITION_COUNTS_AT`), all read only but
/// the counters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct View {
    k: u8,
    slot: u8,
    dword: u32,
    positions: bool,
}

impl std::fmt::Display for Binding {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (class, what) = match self.kind {
            4 if self.structure() => ('t', "ray-tracing structure"),
            1 => ('s', "sampler"),
            2 => ('b', "constant buffer"),
            3 => ('t', "typed SRV"),
            4 => ('t', "raw SRV"),
            5 => ('t', "structured SRV"),
            6 => ('u', "typed UAV"),
            7 => ('u', "raw UAV"),
            8 => ('u', "structured UAV"),
            9 => ('u', "structured UAV with a counter"),
            _ => ('?', "resource of unknown type"),
        };
        write!(f, "{what} {class}{}", self.lower)?;
        if self.upper != self.lower {
            write!(f, "..{}", self.upper)?;
        }
        write!(f, " space{}", self.space)
    }
}

/// A replacement filename's 16 lowercase hexadecimal digits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct ReplacementHash(u64);

impl ReplacementHash {
    fn parse(hash: &str) -> Option<Self> {
        if hash.len() != 16 || !hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f')) {
            return None;
        }
        u64::from_str_radix(hash, 16).ok().map(Self)
    }
}

impl std::fmt::Display for ReplacementHash {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:016x}", self.0)
    }
}

type ReplacementKey = (ReplacementHash, &'static str);

// PSV0 identifies the host registers but cannot tell us which guest entry
// belongs in each one. These are source inputs, available even when building
// larp-gpu alone, before the application's DXC pass. Compare parsed values
// so line endings and comments do not affect runtime selection.
macro_rules! promotion_contract {
    ($stem:literal) => {
        ($stem, [
            include_str!(concat!("../../../shaders/replace/", $stem, ".cbvs")),
            include_str!(concat!("../../../shaders/replace/", $stem, ".srvs")),
            include_str!(concat!("../../../shaders/replace/", $stem, ".tsrvs")),
            include_str!(concat!("../../../shaders/replace/", $stem, ".tuavs")),
        ])
    };
}

const PROMOTIONS: &[(&str, [&str; 4])] = &[
    promotion_contract!("117143a278e9a631.compute"),
    promotion_contract!("2dc364df5d3278b8.compute"),
    promotion_contract!("34fb51b8a0312e82.compute"),
    promotion_contract!("488b12f581b37bfc.compute"),
    promotion_contract!("731a39171b568298.compute"),
    promotion_contract!("8cb27ccf2d50c606.compute"),
    promotion_contract!("922e1d0ee1e19a85.compute"),
    promotion_contract!("940c2635dc1312f4.compute"),
    promotion_contract!("982f3cccd5c04294.compute"),
    promotion_contract!("ab5455fc6abb804f.compute"),
    promotion_contract!("be6ce5d849d51127.compute"),
    promotion_contract!("d9978c76c746d809.compute"),
    promotion_contract!("f0c91b4d2578f5bf.compute"),
];

/// The two halves of the fog and cloud reconstruction, which run on tiles side by side and write
/// the same textures (`ReconstructRaymarchClassifiedFull` and `..NoAlpha`). Up to v0.7.1 the first
/// one's `.tuavs` had six of its nine outputs exchanged: stair-stepped blocks in the sky (#91). A
/// `shader-replace` folder left from then beside a newer executable brought them back unnoticed,
/// as the register shapes are right. `LARP_FOG_TARGETS=0` takes such a folder as it is.
const FOG_PAIR: [&str; 2] = ["982f3cccd5c04294.compute", "d9978c76c746d809.compute"];

fn fog_contract_on() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !std::env::var("LARP_FOG_TARGETS")
            .is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"))
    })
}

/// A usable file of the folder.
struct File {
    path: PathBuf,
    /// The container, its digest set if the file's did not match.
    bytes: Vec<u8>,
    /// Whether the file's digest was wrong (zero: compiled without
    /// validation) and was set.
    digest_set: bool,
    bindings: Vec<Binding>,
    /// The structure views its `.views` file declares (none without one).
    views: Vec<View>,
    /// Its `.views` file has a `heap` line: it picks structures from the view heap.
    heap: bool,
    /// Native root CBVs declared by `<hash>.<stage>.cbvs`: `(b_reg, table_slot, entry)`.
    cbvs: Vec<(u8, u8, u32)>,
    /// Native root SRVs declared by `<hash>.<stage>.srvs`: `(t_reg, table_slot, entry, max_bytes)`.
    srvs: Vec<(u8, u8, u32, u32)>,
    /// User-data dword index for `USER_PROMOTED_SRV_SHIFTS` declared by `.srvs` or `.tsrvs`.
    srv_shift_dword: Option<u32>,
    /// Tier-3 1-DWORD descriptor-table SRVs declared by `<hash>.<stage>.tsrvs`:
    /// `(t_reg, table_slot, entry, encoded_shape)` in `PROMOTED_TABLE_SRV_SPACE`.
    tsrvs: Vec<(u8, u8, u32, u8)>,
    /// Optional `shift <dword>` declared by `.tsrvs` when `.srvs` is absent.
    tsrv_shift_dword: Option<u32>,
    /// 1-DWORD descriptor-table texture, typed-buffer and raw-buffer UAVs declared by
    /// `<hash>.<stage>.tuavs`: `(u_reg, table_slot, entry, encoded_shape)` in
    /// `PROMOTED_TABLE_SRV_SPACE` (`HostShader::promoted_table_uavs`).
    tuavs: Vec<(u8, u8, u32, u8)>,
    /// Optional `shift <dword>` declared by `.tuavs` (for its raw UAVs) when neither `.srvs`
    /// nor `.tsrvs` declares one.
    tuav_shift_dword: Option<u32>,
    /// Its `.interface` file, for a program that does not translate.
    interface: Option<Interface>,
}

impl File {
    /// Older updaters copied the DXIL but skipped promotion declarations. Check
    /// each register before selecting a replacement or hashing it into the manifest.
    fn missing_promotion(&self) -> Option<&Binding> {
        use larp_shader::emit::{PROMOTED_CBV_BASE, PROMOTED_SRV_BASE, PROMOTED_TABLE_SRV_SPACE};

        fn covered(first: u32, last: u32, has: impl Fn(u8) -> bool) -> bool {
            (first..=last).all(|r| u8::try_from(r).is_ok_and(&has))
        }

        self.bindings.iter().find(|b| {
            match (b.space, b.kind) {
                (ROOT_CBV_SPACE, 2) => {
                    !covered(b.lower.max(PROMOTED_CBV_BASE.into()), b.upper, |r| self.cbvs.iter().any(|v| v.0 == r))
                }
                // Higher slots are reserved for structures and the host's own tables.
                (ROOT_CBV_SPACE, 4) if !b.structure() => {
                    let first = b.lower.max(PROMOTED_SRV_BASE.into());
                    let last = b.upper.min(u32::from(SLOT_RTAS) - 1);
                    !covered(first, last, |r| self.srvs.iter().any(|v| v.0 == r))
                }
                (PROMOTED_TABLE_SRV_SPACE, 3 | 4) => {
                    !covered(b.lower, b.upper, |r| {
                        self.tsrvs.iter().any(|&(t, _, _, shape)| t == r && b.matches_shape(shape))
                    })
                }
                // Typed (6) and raw (7) table UAVs.
                (PROMOTED_TABLE_SRV_SPACE, 6 | 7) => !covered(b.lower, b.upper, |r| {
                    self.tuavs.iter().any(|&(u, _, _, shape)| u == r && b.matches_shape(shape))
                }),
                (PROMOTED_TABLE_SRV_SPACE, 5 | 8 | 9) => true,
                _ => false,
            }
        })
    }

    /// Both sets of raw biases share one user-data dword. The root fields
    /// grow from bit 0 and the table fields from bit 30, indexed by register
    /// even if some registers are unused (pipeline::host and draw).
    fn validate_shifts(&self) -> Result<(), String> {
        use larp_shader::emit::PROMOTED_SRV_BASE;
        if let (Some(root), Some(table)) = (self.srv_shift_dword, self.tsrv_shift_dword)
            && root != table
        {
            return Err(format!(".srvs and .tsrvs disagree on shift dword ({root} vs {table})"));
        }
        if let (Some(other), Some(uavs)) = (self.srv_shift_dword.or(self.tsrv_shift_dword), self.tuav_shift_dword)
            && other != uavs
        {
            return Err(format!(".srvs/.tsrvs and .tuavs disagree on shift dword ({other} vs {uavs})"));
        }
        // A raw table UAV's bias is field `15 - base - u_reg` of the same dword
        // (`HostShader::raw_uav_shift_base`, as `pipeline::host` and `draw` bind it), below
        // every raw table SRV's field `15 - t_reg`.
        let base = self.raw_uav_shift_base();
        for &(u, _, _, shape) in &self.tuavs {
            if shape & 0x7f != 11 {
                continue;
            }
            if self.shift_dword().is_none() {
                return Err("raw table UAV without a shift dword".to_owned());
            }
            let Some(field) = 15u8.checked_sub(base).and_then(|f| f.checked_sub(u)) else {
                return Err(format!("raw u{u} space2 has no shift field (u_reg + {base} raw table SRV fields > 15)"));
            };
            if self.srvs.iter().any(|s| s.0.checked_sub(PROMOTED_SRV_BASE) == Some(field)) {
                return Err(format!("t{} space1 and raw u{u} space2 use the same shift bits", PROMOTED_SRV_BASE + field));
            }
        }
        for &(t, _, _, shape) in &self.tsrvs {
            if shape != 11 {
                continue;
            }
            if self.srv_shift_dword.or(self.tsrv_shift_dword).is_none() {
                return Err("raw table SRV without a shift dword".to_owned());
            }
            let root = PROMOTED_SRV_BASE + (15 - t);
            if self.srvs.iter().any(|s| s.0 == root) {
                return Err(format!("t{root} space1 and raw t{t} space2 use the same shift bits"));
            }
        }
        Ok(())
    }

    /// The user-data dword of the raw views' biases (`USER_PROMOTED_SRV_SHIFTS`), from
    /// whichever sidecar declares it.
    fn shift_dword(&self) -> Option<u32> {
        self.srv_shift_dword.or(self.tsrv_shift_dword).or(self.tuav_shift_dword)
    }

    /// The raw table SRV fields ahead of the raw table UAVs' (`HostShader::raw_uav_shift_base`):
    /// one past the highest raw table SRV register, 0 without one. A raw UAV `u<n>`'s bias is
    /// field `15 - base - n`.
    fn raw_uav_shift_base(&self) -> u8 {
        self.tsrvs.iter().filter(|t| t.3 == 11).map(|t| t.0 + 1).max().unwrap_or(0)
    }

    fn has_raw_tuavs(&self) -> bool {
        self.tuavs.iter().any(|u| u.3 & 0x7f == 11)
    }

    /// HostShader counts bundled entries from the end and derives the range
    /// from its endpoints. Only take a whole, ordered t0..tN sidecar. Keep
    /// the registers intact for PSV0 checks and register-indexed raw biases.
    fn tsrv_bundle(&self, enabled: bool) -> u8 {
        if enabled && self.tsrvs.len() >= 2
            && self.tsrvs.iter().enumerate().all(|(i, t)| usize::from(t.0) == i)
        {
            u8::try_from(self.tsrvs.len()).unwrap_or(0)
        } else {
            0
        }
    }

    fn install_tables(&self, host: &mut HostShader, bundle: bool) {
        host.promoted_table_srvs.clone_from(&self.tsrvs);
        host.promoted_bundle = self.tsrv_bundle(bundle);
        // Both host root builders already group all table UAVs into one range.
        host.promoted_table_uavs.clone_from(&self.tuavs);
    }

    fn validate_contract(&self) -> Result<(), String> {
        let stem = self.path.file_stem().and_then(|s| s.to_str()).unwrap_or_default();
        let Some((_, [cbvs, srvs, tsrvs, tuavs])) = PROMOTIONS.iter().find(|(name, _)| *name == stem) else {
            return Ok(());
        };
        if FOG_PAIR.contains(&stem) && !fog_contract_on() {
            return Ok(());
        }
        let (shift, roots) = srvs_of(srvs)?;
        let (table_shift, tables) = tsrvs_of(tsrvs)?;
        let (uav_shift, uavs) = tuavs_of(tuavs)?;
        if self.cbvs != cbvs_of(cbvs)? || self.srvs != roots || self.srv_shift_dword != Some(shift)
            || self.tsrvs != tables || self.tsrv_shift_dword != table_shift
            || self.tuavs != uavs || self.tuav_shift_dword != uav_shift
        {
            return Err("promotion declarations differ from the bundled shader".to_owned());
        }
        Ok(())
    }

    fn validate_sidecars(&self, bundled: bool) -> Result<(), String> {
        use larp_shader::emit::PROMOTED_TABLE_SRV_SPACE;
        if let Some(binding) = self.missing_promotion() {
            return Err(format!("missing or incompatible binding sidecar for {binding}"));
        }
        self.validate_shifts()?;
        if !bundled {
            return Ok(());
        }
        self.validate_contract()?;
        // Also check the reverse direction. An older DXIL with new sidecars
        // must not acquire bindings it never used. Custom packs may declare
        // extra views or leave their declaration to the translation.
        let bound = |space, kind, reg: u8| {
            self.bindings.iter().any(|b| {
                b.space == space && b.kind == kind && (b.lower..=b.upper).contains(&u32::from(reg))
            })
        };
        if self.cbvs.iter().any(|b| !bound(ROOT_CBV_SPACE, 2, b.0))
            || self.srvs.iter().any(|t| !bound(ROOT_CBV_SPACE, 4, t.0))
            || self.tsrvs.iter().any(|t| !bound(PROMOTED_TABLE_SRV_SPACE, if t.3 == 11 { 4 } else { 3 }, t.0))
            || self.tuavs.iter().any(|u| !bound(PROMOTED_TABLE_SRV_SPACE, if u.3 & 0x7f == 11 { 7 } else { 6 }, u.0))
        {
            return Err("binding sidecar declares a register absent from the DXIL".to_owned());
        }
        for k in 0..RTAS_VIEWS {
            let slot = u32::from(SLOT_RTAS + k);
            let required = self.bindings.iter().any(|b| {
                b.space == ROOT_CBV_SPACE && b.structure() && (b.lower..=b.upper).contains(&slot)
            });
            if required != self.views.iter().any(|v| v.k == k) {
                return Err(format!("missing or incompatible .views declaration for t{slot}"));
            }
        }
        Ok(())
    }

    fn uses_promoted_bindings(&self) -> bool {
        !self.cbvs.is_empty()
            || !self.srvs.is_empty()
            || !self.tsrvs.is_empty()
            || !self.tuavs.is_empty()
    }
}

// #585 (KleynArt): compiling the old flat tiled-shadow shader can exhaust
// system memory on Blackwell with the 616-620 Windows drivers (#552, #576).
const SHADOW: ReplacementKey = (ReplacementHash(0x191e_caed_66ee_a3b1), "compute");

// The other three that draw the edge of the sun's shadow by tiles, as long
// programs. Their translations run on the hosts above. The drivers' compiler
// does not get through 922e1d0ee1e19a85 and be6ce5d849d51127: it was still at
// both after 17 minutes, until the memory was gone, so the shaders were never
// prepared (RTX 5060 Laptop with 616.92, RTX 5070 Ti with 616.56).
// ab5455fc6abb804f, for tiles with coloured casters, is held back with them.
const SHADOW_TRANSLATED: [ReplacementHash; 3] = [
    ReplacementHash(0xab54_55fc_6abb_804f),
    ReplacementHash(0x922e_1d0e_e1e1_9a85),
    ReplacementHash(0xbe6c_e5d8_49d5_1127),
];

// iws322112 via lucasreis1 (vodka-rdna #51) and m0rsec (VODKA #1192,
// RX 7900 GRE on RADV). The portable CS_FormulaOperation uses the
// null slot and shared constant-buffer view from view_heap_layout.hlsli.
const FACE_RIG: ReplacementKey = (ReplacementHash(0x0aa7_9340_9479_4dbf), "compute");

fn face_rig_supported(amd: bool, wine: bool, wave: u32, null: u32, heap_view: u32) -> bool {
    amd && wine && wave == 64 && null == 999_999 && heap_view == 606_783
}

// NeonHeron's native float16_t replacement for `f8425d3c03df62a0` (64x64 FP16
// matrix multiply, 5 dispatches/frame). Its three views are read and written as
// unsigned halves, matching the translation's half places (`crate::halves`).
const HALF_PRODUCT: ReplacementKey = (ReplacementHash(0xf842_5d3c_03df_62a0), "compute");
const HALF_PRODUCT_VIEWS: usize = 3;

/// Whether the host device runs 16-bit shader operations natively
/// (`Native16BitShaderOpsSupported`), recorded at device creation.
static NATIVE_HALVES: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_native_halves(on: bool) {
    NATIVE_HALVES.store(on, Relaxed);
}

static HALF_PRODUCT_PROGRAM: OnceLock<(&'static [u8], &'static str)> = OnceLock::new();

/// Registers the built-in native 16-bit DXIL and `.cbvs` declaration for
/// [`HALF_PRODUCT`] (`apps/larp/src/half_product.rs`). Call before [`open`].
pub fn set_half_product(dxil: &'static [u8], cbvs: &'static str) {
    let _ = HALF_PRODUCT_PROGRAM.set((dxil, cbvs));
}

/// Whether [`HALF_PRODUCT`] is active: requires native 16-bit shader ops,
/// the portable 1,000,000-slot view heap (whose null slot is hardcoded),
/// and `LARP_MAX_HALF_PRODUCT` not set to `0`/`off`/`false`.
fn half_product_on(native: bool, null: u32) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    native
        && null == 999_999
        && *ON.get_or_init(|| {
            !std::env::var_os("LARP_MAX_HALF_PRODUCT").is_some_and(|v| {
                v == "0" || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false")
            })
        })
}

/// Parses and validates the built-in [`HALF_PRODUCT_PROGRAM`] once.
fn half_product_form() -> Option<File> {
    let &(bytes, cbvs) = HALF_PRODUCT_PROGRAM.get()?;
    let path = Path::new("f8425d3c03df62a0.compute.dxil");
    let parsed = load_bytes(path, bytes.to_vec(), true).and_then(|(_, mut file)| {
        file.cbvs = cbvs_of(cbvs)?;
        file.validate_sidecars(true)?;
        Ok(file)
    });
    match parsed {
        Ok(file) => Some(file),
        Err(why) => {
            tracing::warn!(%why, "shader replacements: the native 16-bit matrix product is not usable");
            None
        }
    }
}

// Tequila 0.4.0 multi-GPU safety (audits/audit-gpu-vram-shaders.md). The Wave 7
// compute replacement was written and measured for NVIDIA only. Its translation
// is the portable path everywhere else.
const WAVE7_NVIDIA: u64 = 0x5772_4872_8544_d74b;

// These replacements declare `[WaveSize(32)]`. A host whose largest wave is
// narrower (some Intel Arc drivers report 8-16) cannot create the pipeline, so
// these programs keep their translation there. RDNA (32-64) and NVIDIA (32) pass.
const WAVE32_ONLY: [u64; 85] = [
    0x002e_93a6_cc2a_a355,
    0x0273_7aba_304c_298a,
    0x07c9_3bfb_77fe_cebb,
    0x0873_f80d_d84a_3c5c,
    0x08e5_0a38_1bf0_a55d,
    0x0908_c3a8_5098_c08c,
    0x0e64_f14f_ae06_0d04,
    0x0f93_82de_7390_1605,
    0x0fa0_a1fc_b90a_8d21,
    0x1171_43a2_78e9_a631,
    0x11bb_ed94_ee7a_3243,
    0x1250_dc06_56b3_c091,
    0x1782_9ac7_1aab_4e8d,
    0x2219_25bf_9ed4_e06e,
    0x22f3_f0f7_4693_bff9,
    0x2561_af95_77c4_7289,
    0x2dc3_64df_5d32_78b8,
    0x306e_8053_bb5c_7b83,
    0x32ed_072b_9f84_5048,
    0x34fb_51b8_a031_2e82,
    0x3592_426e_3e91_42d8,
    0x36f0_4a4e_d0ad_1d9b,
    0x381e_f164_94cc_782d,
    0x3adb_6fc8_6da1_1a5b,
    0x3d12_1c93_c7f9_a057,
    0x41d9_4341_5588_0e8a,
    0x43ce_3255_529b_200a,
    0x47c4_6db3_87f3_0d7e,
    0x488b_12f5_81b3_7bfc,
    0x4e81_6e1e_f600_ddcf,
    0x51ad_a146_938b_49a2,
    0x534b_3645_dd34_4ab2,
    0x559d_9f01_84e1_5fe3,
    0x5772_4872_8544_d74b,
    0x5e19_7ce9_5da2_d6ad,
    0x5f13_c955_0dc4_ab39,
    0x645f_9200_02a6_a43f,
    0x693d_1d78_7d4a_22eb,
    0x6d7f_e774_5ab9_c6d8,
    0x731a_3917_1b56_8298,
    0x776d_835d_a5ff_a646,
    0x7ec1_22fc_9eed_f367,
    0x8137_8347_8ebb_80e6,
    0x8816_46f6_29ed_5b13,
    0x8cb2_7ccf_2d50_c606,
    0x8e5d_070d_8d47_93ea,
    0x922e_1d0e_e1e1_9a85,
    0x940c_2635_dc13_12f4,
    0x96cc_b14e_f981_fd85,
    0x9701_445d_b7a7_e2f9,
    0x9ac4_b1d1_24bf_5473,
    0x9ad3_5778_22ed_8af2,
    0xa1b2_0bc4_7e3c_9597,
    0xa25e_d0e3_d4d5_21ba,
    0xa41f_0b55_3a07_e79d,
    0xa74a_0746_279f_960d,
    0xa96b_b7e1_9625_fc8d,
    0xaeb9_3e08_8825_0bd3,
    0xafee_a48b_bb99_13ad,
    0xb0f7_1128_0e29_8008,
    0xb1e1_f8b5_8b12_a8bb,
    0xb1eb_5db3_61c1_0621,
    0xb58e_b3ca_6ee4_6427,
    0xb8f3_f797_9d6b_bc50,
    0xbe1e_7049_f0bd_75d0,
    0xbe59_cd59_3738_e557,
    0xbe6c_e5d8_49d5_1127,
    0xc078_2359_1d4c_66c0,
    0xc2d3_fdef_fa83_9418,
    0xc446_97c4_f620_d86e,
    0xca91_c139_2fd0_98a4,
    0xcaf9_6a32_2914_5fa6,
    0xd50c_03da_6d93_5d87,
    0xd5f6_125b_5272_3fc9,
    0xdbdb_f362_9872_7135,
    0xdf11_dcd0_12cd_7382,
    0xe8c9_6235_8d86_2e3f,
    0xe9c3_9e7e_fe3c_508d,
    0xeae3_498e_6553_afa8,
    0xf22a_76fc_b967_ee59,
    0xf607_780a_a8e5_02d0,
    0xf656_e96a_62bb_116b,
    0xf76a_be01_1ea6_78b3,
    0xfb51_5ca9_5d69_4c18,
    0xffd9_788b_a9fe_c033,
];

/// Whether the host can run replacement `hash`: [`WAVE7_NVIDIA`] needs NVIDIA,
/// and the [`WAVE32_ONLY`] programs need a largest wave of at least 32 lanes.
fn host_allows(hash: u64, nvidia: bool, max_wave: u32) -> bool {
    if hash == WAVE7_NVIDIA && !nvidia {
        return false;
    }
    !(WAVE32_ONLY.contains(&hash) && max_wave < 32)
}

/// Replacements whose host group does the work of several console groups, and
/// of how many along x, y and z ([`merged_groups`]). Only for programs that are
/// dispatched directly and take their place from `SV_DispatchThreadID` alone.
const MERGED: [(u64, [u32; 3]); 1] = [(0x34fb_51b8_a031_2e82, [1, 2, 1])];

/// How many console groups along x, y and z one host group of compute program
/// `hash` runs, for the host to dispatch that many times fewer: with the
/// console's count the card also starts the groups past them, which only leave
/// at the program's bounds test. `threads` is the console's group and `dxil`
/// the code in use. 1 each for a program not in [`MERGED`], and where that code
/// has another group than the list says (its translation, another pack's file).
///
/// `LARP_MERGED_GROUPS` (default on; `0`, `off`, `false` or `no` turns it off).
pub(crate) fn merged_groups(hash: &str, threads: Option<[u32; 3]>, dxil: &[u8]) -> [u32; 3] {
    static ON: OnceLock<bool> = OnceLock::new();
    let on = *ON.get_or_init(|| crate::renderopt::enabled_by_default("LARP_MERGED_GROUPS"));
    let host = || group_size(&Container::parse(dxil).ok()?);
    on.then(|| merged_as_listed(hash, threads?, host)).flatten().unwrap_or([1; 3])
}

/// What [`MERGED`] says of `hash`, if a `host` group is that many of the
/// console's `threads`.
fn merged_as_listed(hash: &str, threads: [u32; 3], host: impl FnOnce() -> Option<[u32; 3]>) -> Option<[u32; 3]> {
    let hash = ReplacementHash::parse(hash)?.0;
    let &(_, times) = MERGED.iter().find(|(listed, _)| *listed == hash)?;
    let host = host()?;
    (0..3).all(|d| threads[d].checked_mul(times[d]) == Some(host[d])).then_some(times)
}

/// The `numthreads` of a compute container: in `PSV0`'s runtime info from its
/// version 2 (48 bytes, after the word with that size) on.
fn group_size(c: &Container) -> Option<[u32; 3]> {
    let psv = c.part(FourCC::PSV0)?.data;
    let word = |at: usize| Some(u32::from_le_bytes(psv.get(at..at + 4)?.try_into().ok()?));
    (word(0)? >= 48).then_some([word(40)?, word(44)?, word(48)?])
}

#[cfg(test)]
thread_local! {
    /// For tests on this thread: the `(nvidia, max_wave)` host [`host`] reports.
    /// Unset means an NVIDIA wave32 host, so tests of other gates see every replacement.
    static TEST_HOST: std::cell::Cell<Option<(bool, u32)>> = const { std::cell::Cell::new(None) };
}

/// The host as [`host_allows`] reads it: whether it is NVIDIA, and its largest wave.
fn host() -> (bool, u32) {
    #[cfg(test)]
    return TEST_HOST.get().unwrap_or((true, 32));
    #[cfg(not(test))]
    (larp_shader::emit::host_nvidia(), larp_shader::emit::host_max_wave())
}

/// Replacements that take a group base and whose host group can do two of the
/// console's one-wave groups, 2g and 2g + 1, each in a wave of its own: when the
/// base has the bit `crate::indirect::PAIRED_BASE`. Without it a host group is
/// one of the console's, and its second wave leaves at once.
const PAIRED: [u64; 1] = [0x2dc3_64df_5d32_78b8];

/// Whether compute program `hash` runs its indirect dispatches in parts as such
/// pairs, half as many groups (`crate::indirect::bound_split`): an Ada SM keeps
/// at most 24 thread groups, so with one wave each half of its 48 warps stay
/// empty. `threads` is the console's group and `dxil` the code in use; false for
/// a program not in [`PAIRED`], and where that code has another group than the
/// pair's (its translation, another pack's file).
///
/// `LARP_PAIRED_GROUPS` (default on; `0`, `off`, `false` or `no` turns it off).
pub(crate) fn paired_groups(hash: &str, threads: Option<[u32; 3]>, dxil: &[u8]) -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| crate::renderopt::enabled_by_default("LARP_PAIRED_GROUPS"))
        && paired_as_listed(hash, threads, || group_size(&Container::parse(dxil).ok()?))
}

/// Whether [`PAIRED`] has `hash`, and its `host` group is two of the console's
/// one-wave groups.
fn paired_as_listed(hash: &str, threads: Option<[u32; 3]>, host: impl FnOnce() -> Option<[u32; 3]>) -> bool {
    ReplacementHash::parse(hash).is_some_and(|h| PAIRED.contains(&h.0))
        && threads == Some([8, 4, 1])
        && host() == Some([8, 8, 1])
}

/// Whether `LARP_SHADER_REPLACE` turns the replacements off: `0` or `off`
/// (any case), unless a folder of that name exists. A real pack named `0`
/// still wins, as `rt::opt` expects.
fn kill_switch(value: Option<&std::ffi::OsStr>, is_dir: impl FnOnce(&Path) -> bool) -> bool {
    let Some(value) = value else { return false };
    let off = value == "0" || value.to_str().is_some_and(|v| v.eq_ignore_ascii_case("off"));
    off && !is_dir(Path::new(value))
}

/// MATERIAL (`CS_GenerateMaterialMasks`): Beer RR needs its stock translation.
const BEER_MATERIAL: u64 = 0xf0c9_1b4d_2578_f5bf;

fn skip_for_beer(skipped: &mut Vec<u64>) {
    skipped.push(BEER_MATERIAL);
    skipped.sort_unstable();
    skipped.dedup();
}

/// Parses `LARP_SHADER_REPLACE_SKIP=<comma-separated 16-hex-digit hashes>`.
/// Accepts upper/lowercase hex and an optional `0x` prefix; trims whitespace;
/// ignores empty items; warns on malformed items without dropping valid ones.
fn parse_skip_list(value: Option<&std::ffi::OsStr>) -> Vec<u64> {
    let Some(raw) = value else { return Vec::new() };
    let Some(text) = raw.to_str() else {
        tracing::warn!("LARP_SHADER_REPLACE_SKIP is not valid UTF-8; ignoring");
        return Vec::new();
    };
    let mut out = Vec::new();
    for part in text.split(',') {
        let token = part.trim();
        if token.is_empty() {
            continue;
        }
        let hex = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token)
            .to_ascii_lowercase();
        match ReplacementHash::parse(&hex) {
            Some(hash) => out.push(hash.0),
            None => tracing::warn!(entry = token, "LARP_SHADER_REPLACE_SKIP: ignoring invalid 16-hex-digit hash"),
        }
    }
    out.sort_unstable();
    out.dedup();
    out
}

/// The replacements that average the sun shadow's edge over two or four angles in each frame
/// (`edge_pair` in their sources). The title takes one angle a frame and leaves the rest to its
/// temporal filter, so the edge flickers under a moving car. `LARP_STEADY_SHADOW_EDGES=0` runs
/// the translations of these programs, the title's own edge, instead.
const STEADY_SHADOW_EDGES: [u64; 4] = [
    0x191e_caed_66ee_a3b1,
    0x922e_1d0e_e1e1_9a85,
    0xab54_55fc_6abb_804f,
    0xbe6c_e5d8_49d5_1127,
];

/// Whether `LARP_STEADY_SHADOW_EDGES` asks for the title's own edge.
fn title_shadow_edges(value: Option<&std::ffi::OsStr>) -> bool {
    value.is_some_and(|v| v == "0" || v.eq_ignore_ascii_case("off"))
}

// #939 (ly05010419, LarpCity #5603): only bypass the Blackwell workaround
// for the known structured -O3 build (DXC 1.8.2502.11, cs_6_6, -Qstrip_reflect).
// load() validates the container and recalculates this digest. Older packs,
// custom replacements and other compiler outputs keep the guarded path.
const STRUCTURED_SHADOW: [u8; 16] = [
    0x81, 0xe6, 0xd9, 0xbc, 0xb4, 0xe0, 0x88, 0x58, 0x03, 0xea, 0x12, 0x92, 0xe8, 0x74, 0x84, 0xa3,
];

fn structured_shadow(bytes: &[u8]) -> bool {
    bytes.len() == 40_636 && bytes[4..20] == STRUCTURED_SHADOW
}

/// Called with the selected DXGI adapter, before preparation or gameplay workers start.
pub(crate) fn needs_shadow_od(vendor: u32, wine: bool, name: &str, umd: impl FnOnce() -> Option<u64>) -> bool {
    if vendor != 0x10de || wine {
        return false;
    }
    let name = name.to_ascii_uppercase();
    let mut words = name.split_ascii_whitespace();
    let blackwell = words.clone().any(|word| word == "BLACKWELL")
        || (!words.clone().any(|word| matches!(word, "ADA" | "QUADRO"))
            && words.any(|word| word == "RTX")
            && words.next().is_some_and(|model| {
                let digits = model.strip_suffix("TI").or_else(|| model.strip_suffix('D')).unwrap_or(model);
                matches!(digits.as_bytes(), [b'5', b'0', b'1'..=b'9', b'0'..=b'9'])
            }));
    if !blackwell {
        return false;
    }
    // DXGI 32.0.16.1692 corresponds to NVIDIA 616.92.
    umd().is_some_and(|version| {
        let build = ((version >> 16) & 0xffff) as u32;
        let revision = (version & 0xffff) as u32;
        revision < 10_000 && (61600..62100).contains(&((build % 10) * 10_000 + revision))
    })
}

struct Replacements {
    files: HashMap<ReplacementKey, File>,
    // The folder opens before adapter selection. Only the affected host reads this file.
    shadow_od: OnceLock<Option<File>>,
    // Sorted unique hashes disabled via `LARP_SHADER_REPLACE_SKIP`.
    skipped: Vec<u64>,
    // Built-in native 16-bit replacement for `f8425d3c03df62a0`, once qualified.
    half_product: OnceLock<Option<File>>,
}

/// The usable files of the folder, or why the folder was not read.
static FOLDER: OnceLock<Result<Replacements, String>> = OnceLock::new();

fn parse_bundle_tsrvs(value: Option<&str>) -> bool {
    value
        .map(str::trim)
        .is_some_and(|v| v == "1" || v.eq_ignore_ascii_case("on") || v.eq_ignore_ascii_case("true") || v.eq_ignore_ascii_case("yes"))
}

fn bundle_tsrvs() -> bool {
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| parse_bundle_tsrvs(std::env::var("LARP_REPLACE_TSRV_BUNDLE").ok().as_deref()))
}

/// Programs replaced; files refused (when the folder was read, or at a
/// program's first use); files whose program does not translate.
static REPLACED: AtomicU64 = AtomicU64::new(0);
static REFUSED: AtomicU64 = AtomicU64::new(0);
static UNTRANSLATED: AtomicU64 = AtomicU64::new(0);
/// Programs replaced without a translation (an interface from the layout and the file).
static WITHOUT: AtomicU64 = AtomicU64::new(0);

/// The programs whose replacement in use picks structures from the view heap, by hash.
static HEAP: std::sync::Mutex<Vec<ReplacementHash>> = std::sync::Mutex::new(Vec::new());

/// What `<hash>.<stage>.interface` declares, one per line (`#` begins a comment):
/// - `user <index> group-base`: user-data dword `index` is the number of the first thread
///   group in x (`USER_GROUP_BASE`), which a dispatch in parts sets;
/// - `strides`: the root SRV `t<SLOT_STRIDES> space1`, the stride table of the view heap's
///   buffer views, which also has those views made ready for the dispatch;
/// - `sampler <n> <w0> <w1> <w2> <w3> [compare]`: the immediate sampler `s<n> space0`, the
///   console's four sampler words in hex (a comparison sampler with `compare`), `n` from 0
///   without gaps.
///
/// The rest of the interface is the console layout's (see [`without_translation`]).
#[derive(Debug, Clone, Default)]
struct Interface {
    group_base: Option<u32>,
    strides: bool,
    samplers: Vec<([u32; 4], bool)>,
}

/// The usable file for program `hash` of `stage`.
fn file(hash: &str, stage: &str) -> Option<&'static File> {
    let stage = STAGES.iter().find(|s| s.0 == stage)?.0;
    let key = (ReplacementHash::parse(hash)?, stage);
    files().active(key, crate::host::shadow_od())
}

/// Reads the folder, once. Called at the start of `larp run` and
/// `translate`, before any program is translated; each stops on the error,
/// which names the folders looked for.
pub fn open() -> Result<(), String> {
    FOLDER.get_or_init(|| {
        if kill_switch(std::env::var_os("LARP_SHADER_REPLACE").as_deref(), Path::is_dir) {
            tracing::info!("LARP_SHADER_REPLACE=0: shader replacements are off, every program uses its translation");
            return Ok(Replacements {
                files: HashMap::new(),
                shadow_od: OnceLock::new(),
                skipped: Vec::new(),
                half_product: OnceLock::new(),
            });
        }
        let mut skipped = parse_skip_list(std::env::var_os("LARP_SHADER_REPLACE_SKIP").as_deref());
        if crate::rrraw::state::requested() {
            // Beer RR binds a raw sibling of the stock MATERIAL translation; it refuses a
            // replaced program, so the replacement (a speed-up only) steps aside.
            skip_for_beer(&mut skipped);
            tracing::info!("Beer RR requested: MATERIAL f0c91b4d2578f5bf uses its translation");
        }
        if !skipped.is_empty() {
            let names: Vec<String> = skipped.iter().map(|h| format!("{h:016x}")).collect();
            tracing::info!(count = names.len(), hashes = %names.join(","), "LARP_SHADER_REPLACE_SKIP: skipping replacement shaders");
        }
        if title_shadow_edges(std::env::var_os("LARP_STEADY_SHADOW_EDGES").as_deref()) {
            tracing::info!("LARP_STEADY_SHADOW_EDGES=0: the edge of the sun's shadow is sampled once a frame, as the title does");
            skipped.extend(STEADY_SHADOW_EDGES);
            skipped.sort_unstable();
        }
        let off = larp_shader::emit::switched_off();
        if !off.is_empty() {
            tracing::info!(programs = off.len(), "LARP_WATER_CELLS=0, LARP_TOWER_WINDOWS=0 or LARP_RAIN_WIDTH=0: these programs run as the title has them");
            skipped.extend(off);
            skipped.sort_unstable();
            skipped.dedup();
        }
        let dir = folder()?;
        read_with_skip(&dir, bundled_dir(&dir), skipped)
    }).as_ref().map(|_| ()).map_err(Clone::clone)
}

// The launcher sets LARP_SHADER_REPLACE even for the default folder.
// Compare resolved paths so relative paths and junctions behave identically.
fn bundled_dir(dir: &Path) -> bool {
    if std::env::var_os("LARP_SHADER_REPLACE").is_none() {
        return true;
    }
    let Ok(exe) = std::env::current_exe() else { return false };
    let Ok(default) = exe.with_file_name("shader-replace").canonicalize() else { return false };
    dir.canonicalize().is_ok_and(|path| path == default)
}

/// The usable files, read by [`open`] at the start.
fn files() -> &'static Replacements {
    FOLDER.get().and_then(|f| f.as_ref().ok()).expect("shader_replace::open succeeded at the start")
}

/// A deterministic digest of every active shader replacement (bytes, `.views`,
/// and `.interface`), for the pipeline warm manifest (`pipeline::manifest`).
pub(crate) fn identity() -> [u8; 32] {
    match FOLDER.get() {
        Some(Ok(files)) => files.identity(crate::host::shadow_od()),
        _ => *blake3::hash(b"no shader replacements").as_bytes(),
    }
}

impl Replacements {
    fn needs_sidecar(&self, key: ReplacementKey, guarded: bool) -> bool {
        self.skipped.binary_search(&key.0.0).is_err()
            && key == SHADOW
            && guarded
            && self.files.get(&key).is_some_and(|base| !structured_shadow(&base.bytes))
    }

    /// All lookups (including untranslated programs) and the warm manifest
    /// must agree. A missing or refused sidecar never falls back to -O3.
    fn active(&self, key: ReplacementKey, use_od: bool) -> Option<&File> {
        if self.skipped.binary_search(&key.0.0).is_ok() {
            return None;
        }
        let Some(base) = self.files.get(&key) else {
            if key == HALF_PRODUCT
                && larp_shader::emit::promote_bindings_enabled()
                && half_product_on(NATIVE_HALVES.load(Relaxed), larp_shader::emit::view_heap_limit())
            {
                return self.half_product.get_or_init(half_product_form).as_ref();
            }
            return None;
        };
        // Written with inline ray queries, which this card refuses (`crate::rt::tell_translator`):
        // the translation without them is used.
        if (base.heap || !base.views.is_empty()) && larp_shader::emit::ray_query_stub() {
            return None;
        }
        if base.uses_promoted_bindings() && !larp_shader::emit::promote_bindings_enabled() {
            return None;
        }
        if key == HALF_PRODUCT
            && !half_product_on(NATIVE_HALVES.load(Relaxed), larp_shader::emit::view_heap_limit())
        {
            return None;
        }
        let (nvidia, max_wave) = host();
        if !host_allows(key.0.0, nvidia, max_wave) {
            return None;
        }
        if key == FACE_RIG && !face_rig_supported(
            larp_shader::emit::host_is_amd(),
            crate::host::on_wine(),
            larp_shader::emit::host_max_wave(),
            larp_shader::emit::view_heap_limit(),
            larp_shader::emit::heap_view_slot(),
        ) {
            return None;
        }
        if use_od && key.1 == "compute" && SHADOW_TRANSLATED.contains(&key.0) {
            return None;
        }
        if !self.needs_sidecar(key, use_od) {
            return Some(base);
        }
        self.shadow_od
            .get_or_init(|| {
                let path = base.path.parent()?.join("nvidia-od").join(base.path.file_name()?);
                match load(&path) {
                    Ok((_, mut od)) if od.bytes != base.bytes => {
                        od.views.clone_from(&base.views);
                        od.interface.clone_from(&base.interface);
                        od.heap = base.heap;
                        tracing::info!(file = %path.display(), "Blackwell 616-620: using -Od shadow replacement");
                        Some(od)
                    }
                    result => {
                        let why = result.err().unwrap_or_else(|| "identical to the optimized shader".to_owned());
                        tracing::warn!(file = %path.display(), %why, "Blackwell 616-620: skipping shadow replacement");
                        None
                    }
                }
            })
            .as_ref()
    }

    fn identity(&self, use_od: bool) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        // A replacement for another adapter must not change even the file
        // count. A missing required sidecar still needs its refusal marker.
        let mut selected = Vec::with_capacity(self.files.len() + usize::from(!self.files.contains_key(&HALF_PRODUCT)));
        for key in self
            .files
            .keys()
            .copied()
            .chain((!self.files.contains_key(&HALF_PRODUCT)).then_some(HALF_PRODUCT))
        {
            let file = self.active(key, use_od);
            let guarded = self.needs_sidecar(key, use_od);
            if file.is_some() || guarded {
                selected.push((key, file, guarded));
            }
        }
        selected.sort_unstable_by_key(|(key, _, _)| (key.0.0, key.1));
        hash.update(&(selected.len() as u64).to_le_bytes());
        for (key, file, guarded) in selected {
            if guarded {
                hash.update(b"nvidia-od");
                hash.update(&[u8::from(file.is_some())]);
            }
            let Some(file) = file else { continue };
            hash.update(&key.0.0.to_le_bytes());
            hash.update(&(key.1.len() as u64).to_le_bytes());
            hash.update(key.1.as_bytes());
            hash.update(&(file.bytes.len() as u64).to_le_bytes());
            hash.update(&file.bytes);
            hash.update(&[u8::from(file.heap)]);
            hash.update(&(file.views.len() as u64).to_le_bytes());
            for v in &file.views {
                hash.update(&v.slot.to_le_bytes());
                hash.update(&v.dword.to_le_bytes());
                hash.update(&[u8::from(v.positions)]);
            }
            hash.update(&(file.cbvs.len() as u64).to_le_bytes());
            for &(b_reg, slot, entry) in &file.cbvs {
                hash.update(&[b_reg, slot]);
                hash.update(&entry.to_le_bytes());
            }
            hash.update(&(file.srvs.len() as u64).to_le_bytes());
            for &(t_reg, slot, entry, max_bytes) in &file.srvs {
                hash.update(&[t_reg, slot]);
                hash.update(&entry.to_le_bytes());
                hash.update(&max_bytes.to_le_bytes());
            }
            hash.update(&[u8::from(file.srv_shift_dword.is_some())]);
            hash.update(&file.srv_shift_dword.unwrap_or(0).to_le_bytes());
            hash.update(&(file.tsrvs.len() as u64).to_le_bytes());
            for &(t_reg, slot, entry, shape) in &file.tsrvs {
                hash.update(&[t_reg, slot, shape]);
                hash.update(&entry.to_le_bytes());
            }
            // Only change the pipeline warm manifest when the root layout changes.
            if file.tsrv_bundle(bundle_tsrvs()) != 0 {
                hash.update(b"tsrv bundle");
            }
            hash.update(&[u8::from(file.tsrv_shift_dword.is_some())]);
            hash.update(&file.tsrv_shift_dword.unwrap_or(0).to_le_bytes());
            hash.update(&(file.tuavs.len() as u64).to_le_bytes());
            for &(u_reg, slot, entry, shape) in &file.tuavs {
                hash.update(&[u_reg, slot, shape]);
                hash.update(&entry.to_le_bytes());
            }
            // Only where declared, so every file without one keeps its identity.
            if let Some(dword) = file.tuav_shift_dword {
                hash.update(b"tuav shift");
                hash.update(&dword.to_le_bytes());
            }
            match &file.interface {
                Some(iface) => {
                    hash.update(&[1]);
                    hash.update(&[u8::from(iface.group_base.is_some())]);
                    hash.update(&iface.group_base.unwrap_or(0).to_le_bytes());
                    hash.update(&[u8::from(iface.strides)]);
                    hash.update(&(iface.samplers.len() as u64).to_le_bytes());
                    for (words, cmp) in &iface.samplers {
                        for w in words {
                            hash.update(&w.to_le_bytes());
                        }
                        hash.update(&[u8::from(*cmp)]);
                    }
                }
                None => {
                    hash.update(&[0]);
                }
            }
        }
        *hash.finalize().as_bytes()
    }
}

/// The replacements' folder: `LARP_SHADER_REPLACE` when set, else the
/// first that exists of `<executable's folder>\shader-replace` and
/// `<executable's folder>\..\..\shader-replace`.
fn folder() -> Result<PathBuf, String> {
    if let Some(dir) = std::env::var_os("LARP_SHADER_REPLACE") {
        return Ok(PathBuf::from(dir));
    }
    let exe = std::env::current_exe()
        .map_err(|e| format!("no replacement shaders: the executable's folder is not known ({e})"))?;
    let at = exe.parent().unwrap_or(Path::new("."));
    let looked: Vec<PathBuf> =
        [Some(at), at.parent().and_then(Path::parent)].into_iter().flatten().map(|d| d.join("shader-replace")).collect();
    looked.iter().find(|d| d.is_dir()).cloned().ok_or_else(|| {
        let looked: Vec<String> = looked.iter().map(|d| d.display().to_string()).collect();
        format!(
            "no replacement shaders: none of these folders exists: {} (LARP_SHADER_REPLACE=<folder> names another)",
            looked.join(", ")
        )
    })
}

include!("retired_shaders.rs");

/// Whether `name` (`<hash>.<stage>.<extension>`) belongs to a retired replacement.
fn retired(name: &str) -> bool {
    RETIRED.iter().any(|r| name.strip_prefix(r).is_some_and(|rest| rest.starts_with('.')))
}

#[cfg(test)]
fn read(dir: &Path, bundled: bool) -> Result<Replacements, String> {
    read_with_skip(dir, bundled, Vec::new())
}

fn read_with_skip(dir: &Path, bundled: bool, mut skipped: Vec<u64>) -> Result<Replacements, String> {
    skipped.sort_unstable();
    skipped.dedup();
    let mut files = HashMap::new();
    let mut refused = 0u64;
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("the replacement shaders' folder {} cannot be read: {e}", dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("reading {}: {e}", dir.display()))?;
        let path = entry.path();
        if path.is_file() && !path.file_name().and_then(|n| n.to_str()).is_some_and(retired) {
            paths.push(path);
        }
    }
    paths.sort();
    let (declarations, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "views"));
    let (cbv_decls, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "cbvs"));
    let (srv_decls, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "srvs"));
    let (tsrv_decls, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "tsrvs"));
    let (tuav_decls, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "tuavs"));
    let (interfaces, paths): (Vec<PathBuf>, Vec<PathBuf>) =
        paths.into_iter().partition(|p| p.extension().is_some_and(|e| e == "interface"));
    for path in paths {
        match load_file(&path, bundled) {
            Ok((key, file)) => {
                files.insert(key, file);
            }
            Err(why) => {
                refused += 1;
                tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
            }
        }
    }
    for path in declarations {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".views").ok_or_else(|| {
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.views".to_owned()
        });
        let declared = declared.and_then(|(hash, stage, _)| {
            let key = (hash, stage);
            if !files.contains_key(&key) {
                return Err(format!(
                    "a declaration of structure views with no usable {}.{}.dxil beside it",
                    key.0, key.1
                ));
            }
            let views = views(&path);
            match views {
                Ok((views, heap)) => {
                    let file = files.get_mut(&key).expect("checked above");
                    file.views = views;
                    file.heap = heap;
                    Ok(())
                }
                Err(why) => {
                    // The container was written to trace these views: without them it is not used.
                    let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                    Err(format!("{why}; the replacement {name} beside it is not used"))
                }
            }
        });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in cbv_decls {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".cbvs")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.cbvs".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("a .cbvs declaration with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                match read_cbvs(&path) {
                    Ok(cbvs) => {
                        files.get_mut(&key).expect("checked above").cbvs = cbvs;
                        Ok(())
                    }
                    Err(why) => {
                        let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                        Err(format!("{why}; the replacement {name} beside it is not used"))
                    }
                }
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in srv_decls {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".srvs")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.srvs".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("a .srvs declaration with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                match read_srvs(&path) {
                    Ok((shift_dword, srvs)) => {
                        let f = files.get_mut(&key).expect("checked above");
                        f.srv_shift_dword = Some(shift_dword);
                        f.srvs = srvs;
                        Ok(())
                    }
                    Err(why) => {
                        let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                        Err(format!("{why}; the replacement {name} beside it is not used"))
                    }
                }
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in tsrv_decls {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".tsrvs")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.tsrvs".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("a .tsrvs declaration with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                match read_tsrvs(&path) {
                    Ok((shift_dword, tsrvs)) => {
                        let f = files.get_mut(&key).expect("checked above");
                        f.tsrv_shift_dword = shift_dword;
                        f.tsrvs = tsrvs;
                        Ok(())
                    }
                    Err(why) => {
                        let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                        Err(format!("{why}; the replacement {name} beside it is not used"))
                    }
                }
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in tuav_decls {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".tuavs")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.tuavs".to_owned())
            .and_then(|(hash, stage, kind)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("a .tuavs declaration with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                let read = if matches!(kind, ShaderKind::Compute | ShaderKind::Pixel) {
                    read_tuavs(&path)
                } else {
                    Err("table UAVs are for compute and pixel programs".to_owned())
                };
                match read {
                    Ok((shift_dword, tuavs)) => {
                        let f = files.get_mut(&key).expect("checked above");
                        f.tuav_shift_dword = shift_dword;
                        f.tuavs = tuavs;
                        Ok(())
                    }
                    Err(why) => {
                        let name = files.remove(&key).map(|f| f.path.display().to_string()).unwrap_or_default();
                        Err(format!("{why}; the replacement {name} beside it is not used"))
                    }
                }
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement refused: {why}; the translation is used");
        }
    }
    for path in interfaces {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        let declared = key(name, ".interface")
            .ok_or_else(|| "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.interface".to_owned())
            .and_then(|(hash, stage, _)| {
                let key = (hash, stage);
                if !files.contains_key(&key) {
                    return Err(format!("an interface with no usable {}.{}.dxil beside it", key.0, key.1));
                }
                let interface = read_interface(&path).inspect_err(|_| {
                    if bundled {
                        files.remove(&key);
                    }
                })?;
                files.get_mut(&key).expect("checked above").interface = Some(interface);
                Ok(())
            });
        if let Err(why) = declared {
            refused += 1;
            tracing::warn!(file = %path.display(), "shader replacement interface refused: {why}");
        }
    }
    files.retain(|_, file| {
        let Err(why) = file.validate_sidecars(bundled) else { return true };
        refused += 1;
        tracing::warn!(
            file = %file.path.display(),
            "shader replacement refused: {why}. \
             Using the translation. Extract the full tequila-win64.zip again (shader-replace/ included)."
        );
        false
    });
    REFUSED.fetch_add(refused, Relaxed);
    tracing::info!(
        folder = %dir.display(),
        usable = files.len(),
        with_structure_views = files.values().filter(|f| !f.views.is_empty()).count(),
        with_interface = files.values().filter(|f| f.interface.is_some()).count(),
        refused,
        "shader replacements: folder read"
    );
    // Wave 12B: the raw versions of the sun's and the lamps' shadow programs
    // (`crate::raw_shadows`, `raw/` beside the others). Read here, once, but only made into
    // pipelines once DLSS Ray Reconstruction has upscaled a frame: without it nothing of them
    // runs and no pipeline, root signature or warm-manifest digest changes.
    let mode = crate::raw_shadows::mode();
    if bundled && crate::leaf_shadows::asked() {
        let stand = with_leaves(&mut files);
        tracing::info!("the sun's shadows of leaves are the PS5 Pro's in {stand} programs (LARP_PRO_LEAF_SHADOWS)");
    }
    let _ = RAW.set(raw_versions(dir, bundled, &files, |group| mode.covers(group)));
    Ok(Replacements { files, shadow_od: OnceLock::new(), skipped, half_product: OnceLock::new() })
}

/// Puts the programs of [`crate::leaf_shadows`] in the place of the folder's, with all that is declared beside those. One that the folder has not, or
/// that binds anything else there, is left. How many there are.
fn with_leaves(files: &mut HashMap<ReplacementKey, File>) -> usize {
    let mut stand = 0;
    for (hash, code) in crate::leaf_shadows::LEAVES {
        let Some(file) = files.get_mut(&(ReplacementHash(hash), "compute")) else { continue };
        match load_bytes(&file.path, code.to_vec(), true) {
            Ok((_, new)) if same_bindings(&new.bindings, &file.bindings) => {
                file.bytes = new.bytes;
                file.digest_set = false;
                stand += 1;
            }
            Ok(_) => tracing::warn!(file = %file.path.display(), "it binds other things than its version for leaves, and stays"),
            Err(why) => tracing::warn!("the version of {hash:016x} for leaves: {why}"),
        }
    }
    stand
}

fn same_bindings(a: &[Binding], b: &[Binding]) -> bool {
    let list = |of: &[Binding]| {
        let mut all: Vec<_> = of.iter().map(|b| (b.kind, b.space, b.lower, b.upper, b.resource_kind)).collect();
        all.sort_unstable();
        all
    };
    list(a) == list(b)
}

/// A raw version of a shadow program (`crate::raw_shadows`) and whether a replacement in the
/// folder above stands for the same program (else the translation does: Tequila replaces neither
/// of the sun's two blurs, `c256ba4a5ae07ebe` and `58eaf4a171102e0a`).
struct RawVersion {
    file: File,
    replaced: bool,
}

/// The groups whose raw versions are all there, and those versions (by the program they stand in
/// for) where they are others than the replacement in use ([`raw_versions`]).
struct RawVersions {
    groups: Vec<Group>,
    versions: HashMap<ReplacementKey, RawVersion>,
}

/// Read by [`read`] at the start, with the folder.
static RAW: OnceLock<RawVersions> = OnceLock::new();

/// The raw shadow programs built into the executable (`<16 hex>.compute.dxil`, bytes), set once
/// by it before the folder is read ([`set_built_in_raw`]).
static BUILT_IN_RAW: OnceLock<&'static [(&'static str, &'static [u8])]> = OnceLock::new();

/// Hands the raw shadow programs built into the executable to [`raw_versions`], which uses them
/// in place of `shader-replace/raw/`. Call before the replacement folder is read.
pub fn set_built_in_raw(programs: &'static [(&'static str, &'static [u8])]) {
    let _ = BUILT_IN_RAW.set(programs);
}

fn built_in_raw(name: &str) -> Option<&'static [u8]> {
    BUILT_IN_RAW.get()?.iter().find(|(n, _)| *n == name).map(|(_, bytes)| *bytes)
}

/// The raw versions of the shadow programs (`crate::raw_shadows`) of the groups `wanted` asks for:
/// for each program of a group, `raw/<hash>.compute.dxil` in `dir`, to run in place of the
/// program with what is bound for it (its `.views` and `.interface` declare for both). All of a
/// group's or none: a group with one of them missing or unusable stays as before, with a warning.
/// A raw version the same as the replacement is left out, as that serves both ways.
///
/// Adapted from NEAT v0.2.0 (clemthohere/NEAT-Xbox-compatibility-layer), GPL-3.0-or-later. Tequila
/// departure: a program with no replacement in `files` keeps its raw version (`replaced: false`);
/// whether the translation's interface declares all it binds is checked when its pipeline is made
/// ([`raw_code`]), and if not its group stays as before for the run.
fn raw_versions(
    dir: &Path,
    bundled: bool,
    files: &HashMap<ReplacementKey, File>,
    wanted: impl Fn(Group) -> bool,
) -> RawVersions {
    let folder = dir.join("raw");
    let mut groups = Vec::new();
    let mut versions = HashMap::new();
    for group in Group::ALL.into_iter().filter(|&group| wanted(group)) {
        let loaded = group
            .hashes()
            .map(|hash| {
                let name = format!("{hash}.compute.dxil");
                let path = folder.join(&name);
                // Built into tequila.exe first (0.5.1): a release ZIP without `raw/` stays
                // installable by the 0.4.3 updater, which refuses that folder. A loose file is the
                // fallback for builds made without the programs.
                let loaded = match built_in_raw(&name) {
                    Some(bytes) => load_bytes(&path, bytes.to_vec(), bundled),
                    None => load_file(&path, bundled),
                };
                loaded.map_err(|e| format!("{}: {e}", path.display()))
            })
            .collect::<Result<Vec<(ReplacementKey, File)>, String>>();
        match loaded {
            Ok(loaded) => {
                let programs = loaded.len();
                versions.extend(loaded.into_iter().filter_map(|(key, file)| match files.get(&key) {
                    Some(base) if base.bytes == file.bytes => None,
                    base => Some((key, RawVersion { file, replaced: base.is_some() })),
                }));
                groups.push(group);
                tracing::info!(
                    programs,
                    "{}: raw while Ray Reconstruction upscales, with the programs in {}",
                    group.name(),
                    folder.display()
                );
            }
            Err(why) => {
                tracing::warn!("{}: as before in this run, its raw versions are not all usable: {why}", group.name());
            }
        }
    }
    RawVersions { groups, versions }
}

/// Whether the raw versions of `group`'s programs are all there ([`raw_versions`]).
pub(crate) fn raw_ready(group: Group) -> bool {
    RAW.get().is_some_and(|raw| raw.groups.contains(&group))
}

/// The raw version of compute program `hash` (`crate::raw_shadows`), where that is another than the
/// program in use (`Ok(None)`: the same serves both ways). It runs with what is bound for that one,
/// whose interface is `host` (`replaced`: the replacement's): an error if it binds more, or if the
/// translation runs in place of the replacement it was written beside.
pub(crate) fn raw_code(hash: &str, host: &HostShader, replaced: bool) -> Result<Option<&'static [u8]>, String> {
    let Some(raw) = RAW.get() else { return Ok(None) };
    let Some(key) = ReplacementHash::parse(hash).map(|hash| (hash, "compute")) else { return Ok(None) };
    raw_pick(raw.versions.get(&key), host, replaced)
}

fn raw_pick<'f>(version: Option<&'f RawVersion>, host: &HostShader, replaced: bool) -> Result<Option<&'f [u8]>, String> {
    let Some(version) = version else { return Ok(None) };
    if version.replaced != replaced {
        return Err(if version.replaced {
            "the translation runs in place of the replacement".to_owned()
        } else {
            "a replacement runs where the raw version was made for the translation".to_owned()
        });
    }
    match undeclared(host, &version.file.bindings) {
        Some(b) => Err(format!(
            "{} binds {b}, which is not bound for it (the host declares: {})",
            version.file.path.display(),
            interface(host)
        )),
        None => Ok(Some(version.file.bytes.as_slice())),
    }
}

/// The first of `bindings` that `host` does not declare, or that is unbounded.
fn undeclared<'b>(host: &HostShader, bindings: &'b [Binding]) -> Option<&'b Binding> {
    bindings.iter().find(|b| {
        let unbounded = b.upper < b.lower || b.upper - b.lower >= 256;
        unbounded || (b.lower..=b.upper).any(|r| !declared(host, b, r))
    })
}

/// The (hash, stage name, stage) a file of the folder is for, by its name:
/// `<16 lower-case hex digits>.<stage><suffix>`.
fn key(name: &str, suffix: &str) -> Option<(ReplacementHash, &'static str, ShaderKind)> {
    let (hash, stage) = name.strip_suffix(suffix)?.split_once('.')?;
    let hash = ReplacementHash::parse(hash)?;
    STAGES.iter().find(|s| s.0 == stage).map(|s| (hash, s.0, s.1))
}

/// The structure views a `.views` file declares: one per line, `<k> <root
/// parameter> <dword>` (decimal; `#` begins a comment), `k` below
/// `RTAS_VIEWS` and each at most once, the dword a multiple of 8 (a view
/// descriptor is 32 bytes), optionally followed by the word `positions`
/// ([`View`]); and a line `heap` for a replacement that also picks
/// structures from the view heap. Whether it has that line.
fn views(path: &Path) -> Result<(Vec<View>, bool), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    let mut views: Vec<View> = Vec::new();
    let mut heap = false;
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        if line == "heap" {
            heap = true;
            continue;
        }
        let bad =
            |what: &str| format!("line {}: {what} (a line is `<k> <root parameter> <dword>` [positions])", n + 1);
        let mut words: Vec<&str> = line.split_whitespace().collect();
        let positions = words.len() == 4 && words[3] == "positions";
        if positions {
            words.pop();
        }
        let words: Vec<u32> = words
            .into_iter()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| bad("not three decimal numbers"))?;
        let &[k, slot, dword] = words.as_slice() else {
            return Err(bad("not three numbers"));
        };
        if k >= u32::from(RTAS_VIEWS) {
            return Err(bad(&format!("structure view {k}: there are {RTAS_VIEWS} (t{SLOT_RTAS}..)")));
        }
        let slot = u8::try_from(slot).map_err(|_| bad(&format!("root parameter {slot}")))?;
        if dword % 8 != 0 {
            return Err(bad(&format!("dword {dword} is not the start of a descriptor (a multiple of 8)")));
        }
        if views.iter().any(|v| u32::from(v.k) == k) {
            return Err(bad(&format!("structure view {k} declared twice")));
        }
        views.push(View { k: k as u8, slot, dword, positions });
    }
    if views.is_empty() {
        return Err("it declares no structure view".to_owned());
    }
    Ok((views, heap))
}

/// Native root CBVs a `.cbvs` sidecar declares: one per line,
/// `<b_reg> <table_root_slot> <entry_index>` (decimal; `#` begins a comment),
/// `b_reg >= PROMOTED_CBV_BASE` and each at most once.
fn read_cbvs(path: &Path) -> Result<Vec<(u8, u8, u32)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    cbvs_of(&text)
}

fn cbvs_of(text: &str) -> Result<Vec<(u8, u8, u32)>, String> {
    let mut out: Vec<(u8, u8, u32)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what} (expected `<b_reg> <table_slot> <entry>`)", n + 1);
        let words: Vec<u32> = line
            .split_whitespace()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| bad("not three decimal numbers"))?;
        let &[b_reg, slot, entry] = words.as_slice() else {
            return Err(bad("not three numbers"));
        };
        let b_reg = u8::try_from(b_reg)
            .ok()
            .filter(|&r| r >= larp_shader::emit::PROMOTED_CBV_BASE)
            .ok_or_else(|| bad("b_reg out of promoted CBV range"))?;
        let slot = u8::try_from(slot).map_err(|_| bad("root parameter slot out of range"))?;
        if out.iter().any(|&(r, _, _)| r == b_reg) {
            return Err(bad(&format!("root CBV b{b_reg} declared twice")));
        }
        out.push((b_reg, slot, entry));
    }
    if out.is_empty() {
        return Err("it declares no root CBV".to_owned());
    }
    Ok(out)
}

/// Native root SRVs a `.srvs` sidecar declares:
/// - `shift <user_data_dword>` (required once; holds packed 2-bit 4-byte biases);
/// - `<t_reg> <table_root_slot> <entry_index> <max_bytes>` (decimal; `#` begins a comment),
///   `t_reg` in `PROMOTED_SRV_BASE..PROMOTED_SRV_BASE + 16`, `max_bytes` in `16..=65536`.
fn read_srvs(path: &Path) -> Result<(u32, Vec<(u8, u8, u32, u32)>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    srvs_of(&text)
}

fn srvs_of(text: &str) -> Result<(u32, Vec<(u8, u8, u32, u32)>), String> {
    let mut shift_dword: Option<u32> = None;
    let mut out: Vec<(u8, u8, u32, u32)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| {
            format!("line {}: {what} (expected `shift <dword>` or `<t_reg> <table_slot> <entry> <max_bytes>`)", n + 1)
        };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let ["shift", dw] = parts.as_slice() {
            let dw: u32 = dw.parse().map_err(|_| bad("shift dword not a decimal number"))?;
            if dw >= 32 {
                return Err(bad("shift dword out of range (< 32)"));
            }
            if shift_dword.replace(dw).is_some() {
                return Err(bad("shift dword declared twice"));
            }
            continue;
        }
        let words: Vec<u32> = parts
            .into_iter()
            .map(str::parse)
            .collect::<Result<_, _>>()
            .map_err(|_| bad("not four decimal numbers"))?;
        let &[t_reg, slot, entry, max_bytes] = words.as_slice() else {
            return Err(bad("not four numbers"));
        };
        let t_reg = u8::try_from(t_reg)
            .ok()
            .filter(|&r| {
                r >= larp_shader::emit::PROMOTED_SRV_BASE
                    && r < larp_shader::emit::PROMOTED_SRV_BASE + 16
                    && r < larp_shader::emit::sites::SLOT_RTAS
            })
            .ok_or_else(|| bad("t_reg out of promoted SRV range"))?;
        let slot = u8::try_from(slot).map_err(|_| bad("root parameter slot out of range"))?;
        if !(16..=0x1_0000).contains(&max_bytes) {
            return Err(bad("max_bytes out of range (16..=65536)"));
        }
        if out.iter().any(|&(r, _, _, _)| r == t_reg) {
            return Err(bad(&format!("root SRV t{t_reg} declared twice")));
        }
        out.push((t_reg, slot, entry, max_bytes));
    }
    if out.is_empty() {
        return Err("it declares no root SRV".to_owned());
    }
    let Some(shift) = shift_dword else {
        return Err("missing `shift <dword>` line".to_owned());
    };
    Ok((shift, out))
}

/// Tier-3 1-DWORD descriptor-table SRVs a `.tsrvs` sidecar declares (`space2`).
fn read_tsrvs(path: &Path) -> Result<(Option<u32>, Vec<(u8, u8, u32, u8)>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    tsrvs_of(&text)
}

fn tsrvs_of(text: &str) -> Result<(Option<u32>, Vec<(u8, u8, u32, u8)>), String> {
    let mut shift_dword: Option<u32> = None;
    let mut out: Vec<(u8, u8, u32, u8)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| {
            format!(
                "line {}: {what} (expected `shift <dword>` or `<t_reg> <table_slot> <entry> <shape>`)",
                n + 1
            )
        };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let ["shift", dw] = parts.as_slice() {
            let dw: u32 = dw.parse().map_err(|_| bad("shift dword not a decimal number"))?;
            if dw >= 32 {
                return Err(bad("shift dword out of range (< 32)"));
            }
            if shift_dword.replace(dw).is_some() {
                return Err(bad("shift dword declared twice"));
            }
            continue;
        }
        let &[t_s, slot_s, entry_s, shape_s] = parts.as_slice() else {
            return Err(bad("expected four tokens"));
        };
        let t_reg: u8 = t_s.parse().map_err(|_| bad("t_reg out of range"))?;
        let slot: u8 = slot_s.parse().map_err(|_| bad("root parameter slot out of range"))?;
        let entry: u32 = entry_s.parse().map_err(|_| bad("entry index out of range"))?;
        let shape: u8 = match shape_s {
            "raw" => 11,
            "buf" => 10,
            "bufu" => 10 | 0x80,
            "tex1d" => 1,
            "tex1du" => 1 | 0x80,
            "tex2d" => 2,
            "tex2du" => 2 | 0x80,
            "tex3d" => 4,
            "tex3du" => 4 | 0x80,
            "texcube" => 5,
            "tex1darray" => 6,
            "tex2darray" => 7,
            "tex2darrayu" => 7 | 0x80,
            _ => return Err(bad("unknown SRV shape")),
        };
        if shape == 11 && t_reg >= 16 {
            return Err(bad("raw table SRV t_reg must be < 16"));
        }
        if out.iter().any(|&(r, _, _, _)| r == t_reg) {
            return Err(bad(&format!("table SRV t{t_reg} space2 declared twice")));
        }
        out.push((t_reg, slot, entry, shape));
    }
    if out.is_empty() {
        return Err("it declares no table SRV".to_owned());
    }
    Ok((shift_dword, out))
}

const MOST_TABLE_UAVS: usize = 16;

/// 1-DWORD descriptor-table texture, typed-buffer and raw-buffer UAVs a `.tuavs`
/// sidecar declares (`space2`), and its optional `shift <dword>`.
fn read_tuavs(path: &Path) -> Result<(Option<u32>, Vec<(u8, u8, u32, u8)>), String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    tuavs_of(&text)
}

fn tuavs_of(text: &str) -> Result<(Option<u32>, Vec<(u8, u8, u32, u8)>), String> {
    let mut shift_dword: Option<u32> = None;
    let mut out: Vec<(u8, u8, u32, u8)> = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| {
            format!("line {}: {what} (expected `shift <dword>` or `<u_reg> <table_slot> <entry> <shape>`)", n + 1)
        };
        let parts: Vec<&str> = line.split_whitespace().collect();
        if let ["shift", dw] = parts.as_slice() {
            let dw: u32 = dw.parse().map_err(|_| bad("shift dword not a decimal number"))?;
            if dw >= 32 {
                return Err(bad("shift dword out of range (< 32)"));
            }
            if shift_dword.replace(dw).is_some() {
                return Err(bad("shift dword declared twice"));
            }
            continue;
        }
        let &[u_s, slot_s, entry_s, shape_s] = parts.as_slice() else {
            return Err(bad("expected four tokens"));
        };
        let u_reg: u8 = u_s.parse().map_err(|_| bad("u_reg out of range"))?;
        let slot: u8 = slot_s.parse().map_err(|_| bad("root parameter slot out of range"))?;
        let entry: u32 = entry_s.parse().map_err(|_| bad("entry index out of range"))?;
        let shape: u8 = match shape_s {
            "raw" => 11,
            "rawu" => 11 | 0x80,
            "buf" => 10,
            "bufu" => 10 | 0x80,
            "tex1d" => 1,
            "tex1du" => 1 | 0x80,
            "tex2d" => 2,
            "tex2du" => 2 | 0x80,
            "tex3d" => 4,
            "tex3du" => 4 | 0x80,
            "tex1darray" => 6,
            "tex2darray" => 7,
            "tex2darrayu" => 7 | 0x80,
            _ => return Err(bad("unknown UAV shape")),
        };
        if shape & 0x7f == 11 && u_reg >= 16 {
            return Err(bad("raw table UAV u_reg must be < 16"));
        }
        if out.iter().any(|&(r, _, _, _)| r == u_reg) {
            return Err(bad(&format!("table UAV u{u_reg} space2 declared twice")));
        }
        out.push((u_reg, slot, entry, shape));
    }
    if out.is_empty() {
        return Err("it declares no table UAV".to_owned());
    }
    if out.len() > MOST_TABLE_UAVS {
        return Err(format!("it declares {} table UAVs, more than {MOST_TABLE_UAVS}", out.len()));
    }
    Ok((shift_dword, out))
}

/// What an `.interface` file declares ([`Interface`]).
fn read_interface(path: &Path) -> Result<Interface, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("unreadable: {e}"))?;
    let mut f = Interface::default();
    for (n, line) in text.lines().enumerate() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.is_empty() {
            continue;
        }
        let bad = |what: &str| format!("line {}: {what}", n + 1);
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["user", index, "group-base"] => {
                let index = index.parse().map_err(|_| bad("not a decimal user-data dword"))?;
                if f.group_base.replace(index).is_some() {
                    return Err(bad("the group base declared twice"));
                }
            }
            ["strides"] => f.strides = true,
            ["sampler", at, w @ ..] if (4..=5).contains(&w.len()) => {
                let at: usize = at.parse().map_err(|_| bad("not a decimal sampler number"))?;
                if at != f.samplers.len() {
                    return Err(bad(&format!("sampler {at} where s{} comes next", f.samplers.len())));
                }
                let compare = match w.get(4) {
                    None => false,
                    Some(&"compare") => true,
                    Some(_) => return Err(bad("the word after the sampler's four is not `compare`")),
                };
                let mut words = [0u32; 4];
                for (k, word) in w[..4].iter().enumerate() {
                    words[k] = u32::from_str_radix(word.trim_start_matches("0x"), 16)
                        .map_err(|_| bad("a sampler word that is not hex"))?;
                }
                f.samplers.push((words, compare));
            }
            _ => {
                return Err(bad(
                    "not `user <index> group-base`, `strides` or `sampler <n> <four hex words> [compare]`",
                ));
            }
        }
    }
    Ok(f)
}

/// A file of the folder: its key (hash, stage) and contents, or why it is
/// refused.
fn load(path: &Path) -> Result<(ReplacementKey, File), String> {
    // The guarded variant is loaded lazily after adapter selection.
    load_file(path, path.parent().and_then(Path::parent).is_some_and(bundled_dir))
}

fn load_file(path: &Path, bundled: bool) -> Result<(ReplacementKey, File), String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    if key(name, ".dxil").is_none() {
        return Err(
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.dxil (or .views, a declaration)".to_owned()
        );
    }
    let bytes = std::fs::read(path).map_err(|e| format!("unreadable: {e}"))?;
    load_bytes(path, bytes, bundled)
}

/// [`load_file`] on bytes already read (or built into the executable, [`set_built_in_raw`]):
/// `path` names the program and its file.
fn load_bytes(path: &Path, mut bytes: Vec<u8>, bundled: bool) -> Result<(ReplacementKey, File), String> {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
    let Some((hash, stage, kind)) = key(name, ".dxil") else {
        return Err(
            "not named <16 lower-case hex digits>.<vertex|pixel|compute|mesh>.dxil (or .views, a declaration)".to_owned()
        );
    };
    let c = Container::parse(&bytes).map_err(|e| format!("its container does not parse ({e})"))?;
    if c.size != bytes.len() {
        return Err(format!("{} bytes, its container {}", bytes.len(), c.size));
    }
    let part = c.part(FourCC::DXIL).ok_or("a container without a DXIL part")?;
    let program = DxilProgram::parse(part.data).map_err(|e| format!("its DXIL part does not parse: {e}"))?;
    if program.kind != kind {
        return Err(format!("a {:?} program, named {stage}", program.kind));
    }
    if c.part(FourCC::RTS0).is_some() {
        return Err("it has a root signature of its own (RTS0); the host's is made from the translation".to_owned());
    }
    let bindings = bindings(&c)?;
    let digest = larp_shader::emit::container_digest(&bytes);
    let digest_set = bytes[4..20] != digest;
    if digest_set {
        if bundled {
            return Err("invalid DXIL digest; restore shader-replace from the matching release".to_owned());
        }
        bytes[4..20].copy_from_slice(&digest);
    }
    let file = File {
        path: path.to_owned(),
        bytes,
        digest_set,
        bindings,
        views: Vec::new(),
        heap: false,
        cbvs: Vec::new(),
        srvs: Vec::new(),
        srv_shift_dword: None,
        tsrvs: Vec::new(),
        tsrv_shift_dword: None,
        tuavs: Vec::new(),
        tuav_shift_dword: None,
        interface: None,
    };
    Ok(((hash, stage), file))
}

/// The resources a container binds by register (`PSV0`: the runtime
/// info's size and the info, the resource count, the record size, the
/// records, each starting type, space, lower and upper register, from
/// version 1 (24-byte records) then the resource kind and flags).
fn bindings(c: &Container) -> Result<Vec<Binding>, String> {
    let psv = c.part(FourCC::PSV0).ok_or("no PSV0 part: its bindings cannot be checked")?.data;
    let word = |at: usize| {
        psv.get(at..at + 4)
            .map(|b| u32::from_le_bytes(b.try_into().expect("4 bytes")))
            .ok_or_else(|| "a PSV0 part cut short".to_owned())
    };
    let info = word(0)? as usize;
    let count = word(4 + info)? as usize;
    if count == 0 {
        return Ok(Vec::new());
    }
    let stride = word(8 + info)? as usize;
    if stride < 16 {
        return Err(format!("PSV0 resource records of {stride} bytes"));
    }
    (0..count)
        .map(|i| {
            let at = 12 + info + i * stride;
            Ok(Binding {
                kind: word(at)?,
                space: word(at + 4)?,
                lower: word(at + 8)?,
                upper: word(at + 12)?,
                resource_kind: if stride >= 24 { Some(word(at + 16)?) } else { None },
            })
        })
        .collect()
}

/// Whether the host's root signature declares register `register` of
/// binding `b`'s kind for a stage translated as `host`
/// (`pipeline::host::HostPipeline::new`): user data as root constants at
/// `b0 space0`, root views at `b/t/u<root parameter> space1` (SRVs and UAVs
/// are raw views or, the layer's own, root descriptors), immediate samplers
/// at `s<n> space0`. A structure binds only at a host structure's slot
/// (`t<SLOT_RTAS + k>`), and nothing else does.
fn declared(host: &HostShader, b: &Binding, register: u32) -> bool {
    let root = |slots: &[u8]| b.space == ROOT_CBV_SPACE && u8::try_from(register).is_ok_and(|r| slots.contains(&r));
    let table = |entries: &[(u8, u8, u32, u8)]| {
        b.space == larp_shader::emit::PROMOTED_TABLE_SRV_SPACE
            && u8::try_from(register).is_ok_and(|r| {
                entries.iter().any(|&(tr, _, _, sh)| tr == r && b.matches_shape(sh))
            })
    };
    match b.kind {
        2 => {
            (b.space == USER_DATA_SPACE && register == 0 && host.user_data_dwords() > 0) || root(&host.root_cbvs)
        }
        3 => table(&host.promoted_table_srvs),
        4 => {
            (root(&host.root_srvs) && u8::try_from(register).is_ok_and(is_rtas_slot) == b.structure())
                || table(&host.promoted_table_srvs)
        }
        // A typed UAV: a promoted table UAV (`.tuavs`), at its register.
        6 => table(&host.promoted_table_uavs),
        // A raw UAV: a root UAV (`u<slot> space1`) or a raw promoted table UAV.
        7 => root(&host.root_uavs) || table(&host.promoted_table_uavs),
        1 => b.space == SAMPLER_SPACE && (register as usize) < host.static_samplers.len(),
        _ => false,
    }
}

/// What the host declares for a stage translated as `host`, for the log.
fn interface(host: &HostShader) -> String {
    let slots = |s: &[u8]| s.iter().map(u8::to_string).collect::<Vec<_>>().join(",");
    let user = host
        .user_data
        .iter()
        .map(|u| format!("{}:{}/{:?}/{}", u.index, u.slot, u.root, u.dword))
        .collect::<Vec<_>>()
        .join(" ");
    let (structures, raw): (Vec<u8>, Vec<u8>) = host.root_srvs.iter().partition(|&&s| is_rtas_slot(s));
    format!(
        "user data b0 space0 {} dwords [dword:root parameter/type/dword {user}]; root CBVs b space1 [{}]; raw SRVs t \
         space1 [{}]; structures t space1 [{}]; raw UAVs u space1 [{}]; immediate samplers s0..s{} space0",
        host.user_data_dwords(),
        slots(&host.root_cbvs),
        slots(&raw),
        slots(&structures),
        slots(&host.root_uavs),
        host.static_samplers.len() as i64 - 1,
    )
}

/// The declared structure views, for the log: `t<slot>=<root parameter>/<dword>`, and
/// `+positions` for one declared with them.
fn views_text(views: &[View]) -> String {
    if views.is_empty() {
        return "none declared".to_owned();
    }
    let positions = |v: &View| {
        if v.positions {
            format!("+positions(u{},u{})", crate::rt::SLOT_INSTANCES + v.k, crate::rt::SLOT_POOL)
        } else {
            String::new()
        }
    };
    views
        .iter()
        .map(|v| format!("t{}={}/{}{}", SLOT_RTAS + v.k, v.slot, v.dword, positions(v)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a container binds the positions' pool (`u<SLOT_POOL> space1`).
fn reads_positions(file: &File) -> bool {
    file.bindings.iter().any(|b| {
        b.kind == 7 && b.space == ROOT_CBV_SPACE && (b.lower..=b.upper).contains(&u32::from(crate::rt::SLOT_POOL))
    })
}

/// vkd3d-proton's hash of a shader (`vkd3d_shader_hash`, FNV-1 over the
/// bytes): the name of its dumps (`VKD3D_SHADER_DUMP_PATH`).
fn fnv1(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, &b| h.wrapping_mul(0x0000_0100_0000_01b3) ^ u64::from(b))
}

/// `host` with the structure views `views` declared as the translation of a
/// substituted walk declares them (`emit::sites`): root SRV `SLOT_RTAS + k`,
/// and a user-data dword of kind `USER_RTAS + k` naming the view's table and
/// dword, at the first dword after the translation's last (so the root
/// constants, `user_data_dwords`, cover it). A view the translation already
/// declares must be declared at the same place; why not otherwise.
fn with_views(host: &HostShader, views: &[View]) -> Result<HostShader, String> {
    let mut with = host.clone();
    for v in views {
        let root = RootType::Other(USER_RTAS + u32::from(v.k));
        if let Some(u) = host.user_data.iter().find(|u| u.root == root) {
            if (u.slot, u.dword) != (v.slot, v.dword) {
                return Err(format!(
                    "it declares structure view {} at root parameter {} dword {}, the translation at root parameter {} \
                     dword {}",
                    v.k, v.slot, v.dword, u.slot, u.dword
                ));
            }
        } else {
            let index = with.user_data.iter().map(|u| u.index + 1).max().unwrap_or(0);
            with.user_data.push(UserData { index, slot: v.slot, root, dword: v.dword });
        }
        let slot = SLOT_RTAS + v.k;
        if !with.root_srvs.contains(&slot) {
            with.root_srvs.push(slot);
        }
        if v.positions {
            for slot in [crate::rt::SLOT_INSTANCES + v.k, crate::rt::SLOT_POOL, SLOT_RT_COUNTS] {
                if !with.root_uavs.contains(&slot) {
                    with.root_uavs.push(slot);
                }
            }
        }
    }
    Ok(with)
}

/// Puts the replacement for program `hash` of `stage`, if the folder has a
/// usable one, in place of `host`'s code, with the structure views it
/// declares added to the interface. The file's path when it did.
pub fn apply(hash: &str, stage: &str, host: &mut HostShader) -> Option<&'static Path> {
    let file = file(hash, stage)?;
    let half_product = stage == HALF_PRODUCT.1 && ReplacementHash::parse(hash) == Some(HALF_PRODUCT.0);
    if half_product && host.half_views.len() != HALF_PRODUCT_VIEWS {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            places = ?host.half_views,
            "shader replacement refused: the translation does not read its three views as unsigned halves; the \
             translation is used"
        );
        return None;
    }
    let mut with = match with_views(host, &file.views) {
        Ok(with) => with,
        Err(why) => {
            REFUSED.fetch_add(1, Relaxed);
            tracing::warn!(
                hash,
                stage,
                file = %file.path.display(),
                "shader replacement refused: {why}; the translation is used"
            );
            return None;
        }
    };
    // Hand-written replacements read table CBVs/SRVs through `t252` (`SLOT_TABLES`)
    // and view shifts through `t253` (`SLOT_SHIFTS`), not promoted root CBVs/SRVs or
    // packed shifts. Normalize `with` BEFORE validating replacement bindings so
    // stock `.dxil` replacements are never refused on promoted caches.
    let had_abi_opt = !with.promoted_cbvs.is_empty()
        || !with.promoted_srvs.is_empty()
        || !with.promoted_table_srvs.is_empty()
        || with.packed_shifts;
    if !with.promoted_cbvs.is_empty() {
        with.root_cbvs.retain(|&s| s < larp_shader::emit::PROMOTED_CBV_BASE);
        if !with.root_srvs.contains(&larp_shader::emit::SLOT_TABLES) {
            with.root_srvs.push(larp_shader::emit::SLOT_TABLES);
        }
        with.promoted_cbvs.clear();
    }
    if !with.promoted_srvs.is_empty() || !with.promoted_table_srvs.is_empty() {
        with.root_srvs.retain(|&s| {
            !(s >= larp_shader::emit::PROMOTED_SRV_BASE && s < larp_shader::emit::sites::SLOT_RTAS)
        });
        with.user_data.retain(|u| u.root != RootType::Other(larp_shader::emit::USER_PROMOTED_SRV_SHIFTS));
        if !with.root_srvs.contains(&larp_shader::emit::SLOT_TABLES) {
            with.root_srvs.push(larp_shader::emit::SLOT_TABLES);
        }
        with.promoted_srvs.clear();
    }
    with.promoted_samplers.clear();
    if had_abi_opt {
        with.packed_shifts = false;
        if with.root_srvs.contains(&larp_shader::emit::SLOT_TABLES)
            && !with.root_srvs.contains(&larp_shader::emit::SLOT_SHIFTS)
        {
            with.root_srvs.push(larp_shader::emit::SLOT_SHIFTS);
        }
    }
    let binds_shifts = file.bindings.iter().any(|b| {
        b.kind == 4
            && b.space == ROOT_CBV_SPACE
            && (b.lower..=b.upper).contains(&u32::from(larp_shader::emit::SLOT_SHIFTS))
    });
    if !binds_shifts {
        with.root_srvs.retain(|&s| s != larp_shader::emit::SLOT_SHIFTS);
    }
    let binds_tables = file.bindings.iter().any(|b| {
        b.kind == 4
            && b.space == ROOT_CBV_SPACE
            && (b.lower..=b.upper).contains(&u32::from(larp_shader::emit::SLOT_TABLES))
    });
    if !binds_tables {
        with.root_srvs.retain(|&s| s != larp_shader::emit::SLOT_TABLES);
    }
    for &(b_reg, table_slot, entry) in &file.cbvs {
        if !with.root_cbvs.contains(&b_reg) {
            with.root_cbvs.push(b_reg);
        }
        with.promoted_cbvs.push((b_reg, table_slot, entry));
    }
    let needs_raw_shift =
        !file.srvs.is_empty() || file.tsrvs.iter().any(|&(_, _, _, sh)| sh == 11) || file.has_raw_tuavs();
    if file.has_raw_tuavs() {
        with.user_data.retain(|u| u.root != RootType::Other(larp_shader::emit::USER_PROMOTED_SRV_SHIFTS));
        with.raw_uav_shift_base = file.raw_uav_shift_base();
    }
    if needs_raw_shift {
        let Some(shift_dw) = file.shift_dword() else {
            REFUSED.fetch_add(1, Relaxed);
            return None;
        };
        if with.user_data.iter().any(|u| u.index == shift_dw) {
            REFUSED.fetch_add(1, Relaxed);
            tracing::warn!(
                hash,
                stage,
                file = %file.path.display(),
                shift_dw,
                "shader replacement refused: .srvs/.tsrvs/.tuavs shift dword {shift_dw} collides with existing user_data; the translation is used"
            );
            return None;
        }
        with.user_data.push(UserData {
            index: shift_dw,
            slot: 0,
            root: RootType::Other(larp_shader::emit::USER_PROMOTED_SRV_SHIFTS),
            dword: 0,
        });
    }
    for &(t_reg, table_slot, entry, max_bytes) in &file.srvs {
        if !with.root_srvs.contains(&t_reg) {
            with.root_srvs.push(t_reg);
        }
        with.promoted_srvs.push((t_reg, table_slot, entry, max_bytes));
    }
    file.install_tables(&mut with, bundle_tsrvs());
    if let Some(b) = undeclared(&with, &file.bindings) {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(
            hash,
            stage,
            file = %file.path.display(),
            "shader replacement refused: it binds {b}, which the host does not declare for this program (it \
             declares: {}); the translation is used",
            interface(&with)
        );
        return None;
    }
    *host = with;
    host.dxil = file.bytes.clone();
    // The replacement's own code says how it reads its views: no place is
    // shown an unsigned twin for it (`crate::halves`), except for one that
    // moves unsigned halves as the translation does.
    if !half_product {
        host.half_views.clear();
        host.half_accesses = 0;
    }
    // And it takes every entry of its tables as a view's slot alone: none
    // is named by its bytes' place for it
    // (`larp_shader::emit::BYTES_IN_HEAP`).
    host.slot_views = host
        .user_data
        .iter()
        .filter(|u| u.root == RootType::Table)
        .map(|u| (u.slot, larp_shader::emit::EVERY_ENTRY))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    // (nor are the translation's meetings its)
    host.lds_meetings = [0; 2];
    REPLACED.fetch_add(1, Relaxed);
    if file.heap {
        let hash = ReplacementHash::parse(hash).expect("file validated the replacement hash");
        let mut heap = HEAP.lock().unwrap_or_else(|e| e.into_inner());
        if !heap.contains(&hash) {
            heap.push(hash);
        }
    }
    tracing::info!(
        hash,
        stage,
        file = %file.path.display(),
        size = file.bytes.len(),
        blake3 = %&blake3::hash(&file.bytes).to_hex()[..16],
        vkd3d_hash = format_args!("{:016x}", fnv1(&file.bytes)),
        digest = if file.digest_set { "set (the file's did not match)" } else { "kept" },
        structure_views = %views_text(&file.views),
        heap_structures = file.heap,
        positions = if reads_positions(file) { "read" } else { "not read" },
        interface = %interface(host),
        "shader replaced"
    );
    Some(&file.path)
}

/// Whether the folder has a usable replacement for program `hash` of `stage`.
pub fn has(hash: &str, stage: &str) -> bool {
    file(hash, stage).is_some()
}

/// Whether that replacement brings an interface of its own ([`without_translation`]): the
/// program is known not to translate.
pub(crate) fn has_interface(hash: &str, stage: &str) -> bool {
    file(hash, stage).is_some_and(|f| f.interface.is_some())
}

/// Program `hash` of `stage` does not translate: said if the folder has a
/// replacement for it, which then is not used.
pub fn untranslated(hash: &str, stage: &str) {
    let Some(file) = file(hash, stage) else {
        return;
    };
    if file.interface.is_some() {
        // Its interface from the layout was refused: said there.
        return;
    }
    UNTRANSLATED.fetch_add(1, Relaxed);
    tracing::warn!(
        hash,
        stage,
        file = %file.path.display(),
        "shader replacement not used: the program does not translate, and its binding interface comes from the \
         translation"
    );
}

/// For program `hash` of `stage`, which does not translate, the interface
/// its replacement's `.interface` file asks for, if the folder has both: what
/// [`apply`] then puts the replacement in. Made from the console layout
/// `native`, as the translation binds the same parameters:
/// - user data for each `Constants` and `Table` parameter: dword `d` of the
///   parameter at index `user_data + d` (a parameter's ranges share it);
/// - the table lists `t<SLOT_TABLES>` when a table holds views;
/// - root descriptors (`Descriptor` parameters) as root views `b`, `t` or
///   `u<root parameter> space1` by the kind the used-resource list gives (a
///   root UAV gets no bias dword: the replacement reads it from its start);
/// - what the file adds ([`Interface`]).
///
/// A program with a spilled user-data table is refused (its parameters'
/// dwords are not where the layout says), as is a layout parameter of another
/// kind.
pub fn without_translation(hash: &str, stage: &str, native: &NativeProgram) -> Option<HostShader> {
    let file = file(hash, stage)?;
    let f = file.interface.as_ref()?;
    let refuse = |why: String| {
        REFUSED.fetch_add(1, Relaxed);
        tracing::warn!(hash, stage, file = %file.path.display(), "shader replacement refused: {why}");
        None
    };
    if larp_shader::spill::is_spilled(native) {
        return refuse("the program does not translate and has a spilled user-data table".to_owned());
    }
    let mut host = HostShader {
        stage: native.stage,
        dxil: Vec::new(),
        user_data: Vec::new(),
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
        lds_meetings: [0; 2],
        constant_reads: Vec::new(),
        slot_views: Vec::new(),
        promoted_cbvs: Vec::new(),
        promoted_srvs: Vec::new(),
        promoted_table_srvs: Vec::new(),
        promoted_bundle: 0,
        promoted_samplers: Vec::new(),
        promoted_table_uavs: Vec::new(),
        raw_uav_shift_base: 0,
        packed_shifts: false,
    };
    for p in &native.layout {
        match p.root {
            RootType::Constants | RootType::Table => {
                for dword in 0..p.sgprs.max(1) {
                    let index = u32::from(p.user_data) + dword;
                    if !host.user_data.iter().any(|u| u.index == index) {
                        host.user_data.push(UserData { index, slot: p.slot, root: p.root, dword });
                    }
                }
            }
            RootType::Descriptor => {
                let kinds: Vec<ResourceType> =
                    native.used.iter().filter(|u| u.slot == p.slot && u.root == p.root).map(|u| u.kind).collect();
                let list = match kinds.first() {
                    Some(ResourceType::Cbv) => &mut host.root_cbvs,
                    Some(ResourceType::Srv) => &mut host.root_srvs,
                    Some(ResourceType::Uav) => &mut host.root_uavs,
                    _ => return refuse(format!("root descriptor parameter {} is read as {kinds:?}", p.slot)),
                };
                if !list.contains(&p.slot) {
                    list.push(p.slot);
                }
            }
            RootType::ImmediateSampler | RootType::ResourceHeap | RootType::SamplerHeap => {}
            RootType::Other(n) => return refuse(format!("a layout parameter of kind {n}")),
        }
    }
    let views_in_tables =
        native.used.iter().any(|u| u.root == RootType::Table && !matches!(u.kind, ResourceType::Sampler));
    if views_in_tables {
        host.root_srvs.push(SLOT_TABLES);
    }
    if f.strides {
        host.root_srvs.push(SLOT_STRIDES);
    }
    // The bytes each raw buffer view of the heap begins early by, as the
    // translation binds them for a program that reads views from tables or
    // the heap.
    if views_in_tables || f.strides {
        host.root_srvs.push(SLOT_SHIFTS);
    }
    if let Some(index) = f.group_base {
        if host.user_data.iter().any(|u| u.index == index) {
            return refuse(format!("user-data dword {index} is the layout's and the group base's"));
        }
        host.user_data.push(UserData { index, slot: 0, root: RootType::Other(USER_GROUP_BASE), dword: 0 });
    }
    for &(words, compare) in &f.samplers {
        let mut s = StaticSampler::from_words(words);
        if compare {
            s.filter |= 0x80;
        }
        host.samplers.push(words);
        host.static_samplers.push(s);
    }
    host.user_data.sort_by_key(|u| u.index);
    WITHOUT.fetch_add(1, Relaxed);
    tracing::debug!(
        hash,
        stage,
        file = %file.path.display(),
        interface = %interface(&host),
        "shader replacement: the program does not translate, the replacement's interface is made from the console \
         layout and its .interface file"
    );
    Some(host)
}

/// Whether the replacement in use for program `hash` picks structures from
/// the view heap (its `.views` file's `heap` line).
pub fn heap_structures(hash: &str) -> bool {
    ReplacementHash::parse(hash).is_some_and(|hash| HEAP.lock().unwrap_or_else(|e| e.into_inner()).contains(&hash))
}

/// Programs replaced, files refused and files for programs that do not
/// translate (and have no interface of their own), since the start.
pub fn counts() -> [u64; 3] {
    [REPLACED.load(Relaxed), REFUSED.load(Relaxed), UNTRANSLATED.load(Relaxed)]
}

/// The diagnostics report's line.
#[cfg(feature = "diagnostics")]
pub(crate) fn report() {
    let [replaced, refused, untranslated] = counts();
    let without_translation = WITHOUT.load(Relaxed);
    tracing::debug!(
        replaced,
        without_translation,
        refused,
        untranslated,
        "shader replacements since the start: programs replaced, of which without a translation (an interface \
         from the layout), files refused (when the folder was read or at the program's first use), files for \
         programs that do not translate"
    );
}

#[cfg(test)]
mod tests {
    use super::{File, ReplacementHash, Replacements, SHADOW, key, needs_shadow_od, retired};
    use std::sync::OnceLock;

    #[test]
    fn leaves_take_the_place_of_those_that_bind_the_same() {
        let leaves = crate::leaf_shadows::LEAVES;
        let read = |hash: u64, code: &[u8]| super::load_bytes(&std::path::PathBuf::from(format!("{hash:016x}.compute.dxil")), code.to_vec(), true).unwrap();
        // The folder as the build makes it, where it is there: every one stands, and what is declared beside them stays.
        let built = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/shader-replace");
        if built.join("1250dc0656b3c091.compute.dxil").is_file() {
            let mut files = super::read(&built, true).unwrap().files;
            let before: std::collections::HashMap<_, _> = files.iter().map(|(k, f)| (*k, (f.bytes.clone(), f.views.len(), f.interface.is_some()))).collect();
            assert_eq!(super::with_leaves(&mut files), leaves.len());
            for (key, file) in &files {
                let (bytes, views, interface) = &before[key];
                let leaf = leaves.iter().find(|l| key.1 == "compute" && l.0 == key.0.0);
                assert_eq!(file.bytes, leaf.map_or(&bytes[..], |l| l.1));
                assert_eq!((file.views.len(), file.interface.is_some()), (*views, *interface));
                assert!(leaf.is_none() || *bytes != file.bytes);
            }
        }
        // Another program under one of the names, which binds other things, stays; and none is added.
        let (hash, other) = (leaves[0].0, leaves[1].1);
        let (_, mut file) = read(hash, other);
        file.bindings.pop();
        let mut files = std::collections::HashMap::from([((ReplacementHash(hash), "compute"), file)]);
        assert_eq!(super::with_leaves(&mut files), 0);
        assert_eq!(files.len(), 1);
        assert_eq!(files.values().next().unwrap().bytes, other);
    }

    #[test]
    fn wave7_compute_is_nvidia_only() {
        use super::{WAVE7_NVIDIA, host_allows};
        assert!(host_allows(WAVE7_NVIDIA, true, 32));
        for wave in [0, 16, 32, 64] {
            assert!(!host_allows(WAVE7_NVIDIA, false, wave));
        }
    }

    #[test]
    fn wave32_replacements_need_a_32_lane_host() {
        use super::{WAVE32_ONLY, WAVE7_NVIDIA, host_allows};
        for hash in WAVE32_ONLY {
            for nvidia in [false, true] {
                if hash == WAVE7_NVIDIA && !nvidia {
                    continue;
                }
                assert!(host_allows(hash, nvidia, 32), "{hash:016x}");
                assert!(host_allows(hash, nvidia, 64), "{hash:016x}");
                assert!(!host_allows(hash, nvidia, 16), "{hash:016x}");
                assert!(!host_allows(hash, nvidia, 8), "{hash:016x}");
            }
        }
        // Every other replacement is unaffected, whatever the host.
        assert!(host_allows(0x0aa7_9340_9479_4dbf, false, 16));
        assert!(host_allows(0x191e_caed_66ee_a3b1, false, 0));
    }

    #[test]
    fn wave32_list_matches_the_sources() {
        use std::collections::HashSet;
        fn has_wavesize32(
            path: &std::path::Path,
            dir: &std::path::Path,
            seen: &mut HashSet<std::path::PathBuf>,
        ) -> bool {
            if !seen.insert(path.to_path_buf()) {
                return false;
            }
            let Ok(text) = std::fs::read_to_string(path) else {
                return false;
            };
            for line in text.lines() {
                let code = line.split("//").next().unwrap_or_default();
                if code.contains("[WaveSize(32)]") {
                    return true;
                }
                let trimmed = code.trim();
                if let Some(rest) = trimmed.strip_prefix("#include")
                    && let Some(start) = rest.find('"')
                    && let Some(end) = rest[start + 1..].find('"')
                {
                    let inc = &rest[start + 1..start + 1 + end];
                    if has_wavesize32(&dir.join(inc), dir, seen) {
                        return true;
                    }
                }
            }
            false
        }

        // Keep WAVE32_ONLY strictly sorted and duplicate-free.
        for pair in super::WAVE32_ONLY.windows(2) {
            assert!(pair[0] < pair[1], "WAVE32_ONLY not strictly sorted: {:016x} >= {:016x}", pair[0], pair[1]);
        }

        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        let wave32_set: HashSet<u64> = super::WAVE32_ONLY.into_iter().collect();

        // Forward: every hash in WAVE32_ONLY has a matching source with [WaveSize(32)].
        for hash in super::WAVE32_ONLY {
            let mut matched = false;
            for (stage, _) in super::STAGES {
                let path = dir.join(format!("{hash:016x}.{stage}.hlsl"));
                if path.is_file() {
                    matched = true;
                    let mut seen = HashSet::new();
                    assert!(has_wavesize32(&path, &dir, &mut seen), "{} has no [WaveSize(32)]", path.display());
                }
            }
            assert!(matched, "WAVE32_ONLY entry {hash:016x} has no source in {}", dir.display());
        }

        // Reverse: every non-retired .hlsl declaring [WaveSize(32)] (directly or via #include) is gated.
        let entries = std::fs::read_dir(&dir).expect("read shaders/replace");
        for entry in entries {
            let path = entry.expect("dir entry").path();
            if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("hlsl") {
                continue;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or_default();
            if retired(name) {
                continue;
            }
            let mut seen = HashSet::new();
            if has_wavesize32(&path, &dir, &mut seen) {
                let (hash, _, _) = key(name, ".hlsl").expect("valid replacement hlsl name");
                assert!(wave32_set.contains(&hash.0), "{name} uses [WaveSize(32)] but is missing from WAVE32_ONLY");
            }
        }
    }

    #[test]
    fn merged_groups_are_those_of_the_code_in_use() {
        use super::{MERGED, group_size, merged_as_listed};
        const GI: &str = "34fb51b8a0312e82";
        let console = [8, 4, 1];
        assert_eq!(merged_as_listed(GI, console, || Some([8, 8, 1])), Some([1, 2, 1]));
        // Its translation, and code whose group has the size but not the shape.
        assert_eq!(merged_as_listed(GI, console, || Some(console)), None);
        assert_eq!(merged_as_listed(GI, console, || Some([16, 4, 1])), None);
        assert_eq!(merged_as_listed(GI, console, || None), None);
        // A program not listed is not even read.
        assert_eq!(merged_as_listed("577248728544d74b", [64, 1, 1], || panic!("read")), None);

        // The size as a container has it, and one of a version without it.
        let container = |info: u32| {
            let mut psv = info.to_le_bytes().to_vec();
            psv.resize(4 + info as usize, 0);
            if info >= 48 {
                for (d, n) in [8u32, 8, 1].into_iter().enumerate() {
                    psv[40 + 4 * d..44 + 4 * d].copy_from_slice(&n.to_le_bytes());
                }
            }
            psv.extend(0u32.to_le_bytes());
            let mut c = b"DXBC".to_vec();
            c.extend([0; 16]);
            for word in [1, 44 + psv.len() as u32, 1, 36] {
                c.extend(u32::to_le_bytes(word));
            }
            c.extend(b"PSV0");
            c.extend((psv.len() as u32).to_le_bytes());
            c.extend(psv);
            c
        };
        let size = |info| group_size(&larp_shader::Container::parse(&container(info)).expect("a container"));
        assert_eq!(size(52), Some([8, 8, 1]));
        assert_eq!(size(48), Some([8, 8, 1]));
        assert_eq!(size(36), None);

        // Each source declares a group the listed factors divide, and takes its place
        // from the thread's number alone: neither from the group's nor from the host's group base.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        for (hash, times) in MERGED {
            let path = dir.join(format!("{hash:016x}.compute.hlsl"));
            let text = std::fs::read_to_string(&path).expect("the source of a listed program");
            let code: String =
                text.lines().map(|l| l.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n");
            let threads = code.split("[numthreads(").nth(1).and_then(|r| r.split(')').next()).expect("numthreads");
            let threads: Vec<u32> = threads.split(',').map(|n| n.trim().parse().expect("a number")).collect();
            assert!((0..3).all(|d| threads[d] % times[d] == 0), "{hash:016x}: {threads:?} by {times:?}");
            assert!(code.contains("SV_DispatchThreadID"), "{hash:016x}");
            for other in ["SV_GroupID", "SV_GroupThreadID", "SV_GroupIndex", "groupshared"] {
                assert!(!code.contains(other), "{hash:016x} reads {other}");
            }
        }
    }

    #[test]
    fn active_drops_replacements_the_host_cannot_run() {
        use super::{TEST_HOST, WAVE32_ONLY, WAVE7_NVIDIA};
        struct Restore(Option<(bool, u32)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                TEST_HOST.set(self.0);
            }
        }
        let file = || File {
            path: std::path::PathBuf::from("replacement.compute.dxil"),
            bytes: vec![1],
            digest_set: false,
            bindings: Vec::new(),
            views: Vec::new(),
            interface: None,
            heap: false,
            cbvs: Vec::new(),
            srvs: Vec::new(),
            srv_shift_dword: None,
            tsrvs: Vec::new(),
            tsrv_shift_dword: None,
            tuavs: Vec::new(),
            tuav_shift_dword: None,
        };
        let other = 0x1111_2222_3333_4444;
        let mut files = std::collections::HashMap::new();
        for hash in WAVE32_ONLY.into_iter().chain([other]) {
            files.insert((ReplacementHash(hash), "compute"), file());
        }
        let folder = Replacements {
            files,
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        let seen = |hash| folder.active((ReplacementHash(hash), "compute"), false).is_some();

        let _restore = Restore(TEST_HOST.replace(Some((true, 32))));
        assert!(WAVE32_ONLY.into_iter().all(seen));
        TEST_HOST.set(Some((false, 64)));
        assert!(!seen(WAVE7_NVIDIA));
        assert!(WAVE32_ONLY.into_iter().filter(|&h| h != WAVE7_NVIDIA).all(seen));
        TEST_HOST.set(Some((false, 16)));
        assert!(!WAVE32_ONLY.into_iter().any(seen));
        assert!(seen(other));
        TEST_HOST.set(Some((true, 0)));
        assert!(!WAVE32_ONLY.into_iter().any(seen));
        assert!(seen(other));
    }

    #[test]
    fn paired_groups_are_two_waves_of_the_code_in_use() {
        use super::{PAIRED, paired_as_listed};
        const GATHER: &str = "2dc364df5d3278b8";
        let console = Some([8, 4, 1]);
        assert!(paired_as_listed(GATHER, console, || Some([8, 8, 1])));
        // Its translation or an older file, and a container that does not say.
        assert!(!paired_as_listed(GATHER, console, || console));
        assert!(!paired_as_listed(GATHER, console, || None));
        assert!(!paired_as_listed(GATHER, Some([8, 8, 1]), || panic!("read")));
        // A program not listed is not even read.
        assert!(!paired_as_listed("940c2635dc1312f4", console, || panic!("read")));

        // Each source declares the group of a pair and looks for it in the bit the host sets.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        let bit = crate::indirect::PAIRED_BASE.trailing_zeros();
        for hash in PAIRED {
            let path = dir.join(format!("{hash:016x}.compute.hlsl"));
            let text = std::fs::read_to_string(&path).expect("the source of a listed program");
            let code: String =
                text.lines().map(|l| l.split("//").next().unwrap_or_default()).collect::<Vec<_>>().join("\n");
            assert!(code.contains("[WaveSize(32)]\n[numthreads(8, 8, 1)]"), "{hash:016x}");
            assert!(code.contains(&format!("PAIRED_SHIFT = {bit}u;")), "{hash:016x}");
            assert!(!code.contains("groupshared"), "{hash:016x}");
        }
    }

    #[test]
    fn kill_switch_is_zero_or_off_unless_such_a_folder_exists() {
        use super::kill_switch;
        use std::ffi::OsStr;
        let none = |_: &std::path::Path| false;
        for v in ["0", "off", "OFF", "Off"] {
            assert!(kill_switch(Some(OsStr::new(v)), none), "{v}");
            assert!(!kill_switch(Some(OsStr::new(v)), |_| true), "{v} as a folder");
        }
        for v in ["1", "", "shader-replace", "C:\\packs\\0", "no"] {
            assert!(!kill_switch(Some(OsStr::new(v)), none), "{v}");
        }
        assert!(!kill_switch(None, none));
    }

    #[test]
    fn empty_replacements_have_the_identity_rt_opt_reads_as_off() {
        let folder = Replacements {
            files: std::collections::HashMap::new(),
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        assert_eq!(folder.identity(false), *blake3::hash(&0u64.to_le_bytes()).as_bytes());
        assert_eq!(folder.identity(true), *blake3::hash(&0u64.to_le_bytes()).as_bytes());
    }

    // The switch must name every program with the steady edge and no other.
    #[test]
    fn steady_shadow_edges_name_the_sources() {
        use super::{STEADY_SHADOW_EDGES, title_shadow_edges};
        use std::ffi::OsStr;
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        let mut sources: Vec<u64> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.extension().is_some_and(|e| e == "hlsl"))
            .filter(|p| std::fs::read_to_string(p).is_ok_and(|text| text.contains("bool edge_pair(")))
            .map(|p| {
                let name = p.file_name().unwrap().to_str().unwrap().to_owned();
                u64::from_str_radix(name.strip_suffix(".compute.hlsl").unwrap(), 16).unwrap()
            })
            .collect();
        sources.sort_unstable();
        assert_eq!(sources, STEADY_SHADOW_EDGES);
        for (value, off) in [(None, false), (Some("1"), false), (Some(""), false), (Some("0"), true), (Some("OFF"), true)] {
            assert_eq!(title_shadow_edges(value.map(OsStr::new)), off, "{value:?}");
        }
    }

    // With `LARP_WATER_CELLS=0` every program of ours that fills the water's volumes stays out.
    #[test]
    fn the_water_switch_names_the_sources() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        let off = larp_shader::emit::without_rules(true, false);
        let mut found = 0;
        for path in std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().path()).filter(|p| p.extension().is_some_and(|e| e == "hlsl")) {
            if std::fs::read_to_string(&path).is_ok_and(|text| text.contains("#include \"water_transmission.hlsli\"")) {
                let name = path.file_name().unwrap().to_str().unwrap().to_owned();
                let hash = u64::from_str_radix(name.strip_suffix(".compute.hlsl").unwrap(), 16).unwrap();
                assert!(off.contains(&hash), "{name}");
                found += 1;
            }
        }
        assert_eq!(found, 2);
    }

    #[test]
    fn skip_list_parses_and_skips_individual_hashes() {
        use super::{TEST_HOST, WAVE32_ONLY, parse_skip_list};
        use std::ffi::OsStr;
        struct Restore(Option<(bool, u32)>);
        impl Drop for Restore {
            fn drop(&mut self) {
                TEST_HOST.set(self.0);
            }
        }
        assert!(parse_skip_list(None).is_empty());
        assert!(parse_skip_list(Some(OsStr::new(" ,  , "))).is_empty());
        let parsed = parse_skip_list(Some(OsStr::new(
            " 8bbcbda6008eaa37, 0x6318F669E4F17D65 , 0X0000CAED66EEA3B1, 0x, invalid, 8bbcbda6008eaa37, 1234, ",
        )));
        assert_eq!(parsed, vec![0x0000_caed_66ee_a3b1, 0x6318_f669_e4f1_7d65, 0x8bbc_bda6_008e_aa37]);

        // read_with_skip normalizes an unsorted/duplicate skip list so binary_search stays valid.
        let tmp = std::env::temp_dir().join(format!(
            "larp-skip-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&tmp).unwrap();
        let read_skipped = super::read_with_skip(
            &tmp,
            false,
            vec![0x8bbc_bda6_008e_aa37, 0x0000_caed_66ee_a3b1, 0x8bbc_bda6_008e_aa37],
        )
        .unwrap();
        std::fs::remove_dir_all(&tmp).unwrap();
        assert_eq!(read_skipped.skipped, vec![0x0000_caed_66ee_a3b1, 0x8bbc_bda6_008e_aa37]);

        let skipped_a = ReplacementHash(0x8bbc_bda6_008e_aa37);
        let skipped_b = ReplacementHash(0x6318_f669_e4f1_7d65);
        let kept = ReplacementHash(WAVE32_ONLY[0]);
        let files = [
            ((skipped_a, "compute"), test_file(1)),
            ((skipped_b, "pixel"), test_file(2)),
            ((kept, "compute"), test_file(3)),
            (SHADOW, test_file(4)),
        ]
        .into();
        let _restore = Restore(TEST_HOST.replace(Some((true, 32))));
        let without_skip = Replacements {
            files: [
                ((skipped_a, "compute"), test_file(1)),
                ((skipped_b, "pixel"), test_file(2)),
                ((kept, "compute"), test_file(3)),
                (SHADOW, test_file(4)),
            ]
            .into(),
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        let mut skipped = vec![skipped_a.0, skipped_b.0, SHADOW.0.0];
        skipped.sort_unstable();
        let with_skip = Replacements { files, shadow_od: OnceLock::new(), skipped, half_product: OnceLock::new() };
        assert!(with_skip.active((skipped_a, "compute"), false).is_none());
        assert!(with_skip.active((skipped_b, "pixel"), false).is_none());
        assert!(with_skip.active(SHADOW, true).is_none());
        assert!(!with_skip.needs_sidecar(SHADOW, true));
        assert!(with_skip.active((kept, "compute"), false).is_some());
        assert_ne!(with_skip.identity(false), without_skip.identity(false));
        let only_kept = Replacements {
            files: [((kept, "compute"), test_file(3))].into(),
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        assert_eq!(with_skip.identity(false), only_kept.identity(false));
        assert_eq!(with_skip.identity(true), only_kept.identity(true));
    }

    #[test]
    fn half_product_needs_native_halves_and_the_portable_heap() {
        for (native, null) in [(false, 999_999), (true, 0), (true, 1), (true, 999_998), (true, 2_097_151)] {
            assert!(!super::half_product_on(native, null));
        }
    }

    #[test]
    fn half_product_selection_and_identity_follow_native_halves_and_switch() {
        const CHILD: &str = "LARP_TEST_HALF_PRODUCT";
        // (native_halves, null_slot, switch_value, expected_active)
        let cases = [
            (true, 999_999, None, true),
            (true, 999_999, Some("0"), false),
            (false, 999_999, None, false),
            (true, 2_097_151, None, false),
        ];
        let Ok(case) = std::env::var(CHILD) else {
            for (n, case) in cases.iter().enumerate() {
                let mut child = std::process::Command::new(std::env::current_exe().unwrap());
                child.args(["--exact", std::thread::current().name().unwrap(), "--nocapture"]);
                child
                    .env(CHILD, n.to_string())
                    .env_remove("LARP_MAX_HALF_PRODUCT")
                    .env_remove("LARP_PROMOTE_BINDINGS");
                if let Some(value) = case.2 {
                    child.env("LARP_MAX_HALF_PRODUCT", value);
                }
                let output = child.output().unwrap();
                let stdout = String::from_utf8_lossy(&output.stdout);
                assert!(
                    output.status.success() && stdout.contains("1 passed;"),
                    "{case:?}: {stdout}{}",
                    String::from_utf8_lossy(&output.stderr)
                );
            }
            return;
        };
        let (native, null, _, expected) = cases[case.parse::<usize>().unwrap()];
        super::set_native_halves(native);
        crate::descriptor::translate_as_host(null);
        let other = (ReplacementHash(42), "compute");
        let empty = || Replacements {
            files: [(other, test_file(4))].into(),
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        let baseline = empty().identity(false);
        let with_override = Replacements {
            files: [(other, test_file(4)), (super::HALF_PRODUCT, test_file(9))].into(),
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        assert_eq!(with_override.active(super::HALF_PRODUCT, false).is_some(), expected);
        assert_eq!(with_override.identity(false) != baseline, expected);

        let dxil_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/half-product/f8425d3c03df62a0.compute.dxil");
        if dxil_path.is_file() {
            let bytes: &'static [u8] = std::fs::read(&dxil_path).unwrap().leak();
            let cbvs = include_str!("../../../shaders/half_product/f8425d3c03df62a0.compute.cbvs");
            super::set_half_product(bytes, cbvs);
            let builtin = empty();
            assert_eq!(builtin.active(super::HALF_PRODUCT, false).is_some(), expected);
            assert_eq!(builtin.identity(false) != baseline, expected);
            if expected {
                let file = builtin.active(super::HALF_PRODUCT, false).unwrap();
                assert_eq!(file.cbvs, [(128, 0, 3)]);
                larp_shader::emit::with_promote_cbvs_disabled(|| {
                    assert!(builtin.active(super::HALF_PRODUCT, false).is_none());
                    assert_eq!(builtin.identity(false), baseline);
                });
            }
        }
    }

    #[test]
    fn host_allows_across_amd_intel_and_nvidia() {
        use super::{WAVE32_ONLY, WAVE7_NVIDIA, host_allows};
        let w8_12 = [
            0x1171_43a2_78e9_a631,
            0x11bb_ed94_ee7a_3243,
            0x488b_12f5_81b3_7bfc,
            0x731a_3917_1b56_8298,
            0x8cb2_7ccf_2d50_c606,
            0x922e_1d0e_e1e1_9a85,
            0xbe6c_e5d8_49d5_1127,
        ];
        for hash in w8_12 {
            assert!(WAVE32_ONLY.contains(&hash), "{hash:016x} missing from WAVE32_ONLY");
            // NVIDIA Wave32
            assert!(host_allows(hash, true, 32), "{hash:016x} on NVIDIA");
            // AMD RDNA Wave32/64
            assert!(host_allows(hash, false, 64), "{hash:016x} on AMD RDNA");
            // Intel Arc reporting narrow waves (< 32)
            assert!(!host_allows(hash, false, 16), "{hash:016x} on Intel Arc 16");
            assert!(!host_allows(hash, false, 8), "{hash:016x} on Intel Arc 8");
            assert!(!host_allows(hash, false, 0), "{hash:016x} on unknown host");
        }
        // Wave 7 stays NVIDIA-only even on RDNA Wave64.
        assert!(host_allows(WAVE7_NVIDIA, true, 32));
        assert!(!host_allows(WAVE7_NVIDIA, false, 64));
        assert!(!host_allows(WAVE7_NVIDIA, false, 32));
        assert!(!host_allows(WAVE7_NVIDIA, false, 16));
    }

    #[test]
    fn facial_rig_requires_wave64_on_wine_and_the_portable_heap_layout() {
        use super::face_rig_supported;
        assert!(face_rig_supported(true, true, 64, 999_999, 606_783));
        for (amd, wine, wave, null, heap_view) in [
            (false, true, 64, 999_999, 606_783),
            (true, false, 64, 999_999, 606_783),
            (true, true, 32, 999_999, 606_783),
            (true, true, 0, 999_999, 606_783),
            (true, true, 64, 0, 1),
            (true, true, 64, 2_097_151, 1_703_935),
            (true, true, 64, 999_999, 606_782),
        ] {
            assert!(!face_rig_supported(amd, wine, wave, null, heap_view));
        }
    }

    #[test]
    fn shadow_guard_requires_native_blackwell_and_an_affected_driver() {
        let name = "NVIDIA GeForce RTX 5070 Ti";
        let umd = |revision: u64| (32u64 << 48) | (16u64 << 16) | revision;
        for (revision, expected) in [(1599, false), (1600, true), (1692, true), (2099, true), (2100, false)] {
            assert_eq!(needs_shadow_od(0x10de, false, name, || Some(umd(revision))), expected);
        }
        assert!(!needs_shadow_od(0x10de, false, name, || None));
        assert!(!needs_shadow_od(0x10de, false, name, || Some((15 << 16) | 9144)));
        assert!(!needs_shadow_od(0x10de, true, name, || panic!("Wine")));
        assert!(!needs_shadow_od(0x1002, false, name, || panic!("AMD")));
        for other in ["RTX 4090", "Quadro RTX 5000", "RTX 5000 Ada Generation", "RTX 500", "RTX 50000"] {
            assert!(!needs_shadow_od(0x10de, false, other, || panic!("{other}")));
        }
        for model in ["RTX 5060 Ti", "RTX 5070TI", "RTX 5090 Laptop GPU", "RTX PRO 6000 Blackwell"] {
            assert!(needs_shadow_od(0x10de, false, model, || Some(umd(1692))));
        }
    }

    fn packaged_dir() -> std::path::PathBuf {
        std::env::var_os("LARP_SHADER_REPLACE").map(std::path::PathBuf::from).unwrap_or_else(|| {
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../dist/vodka-win64/shader-replace")
        })
    }

    // #1107: verify the actual DXIL and its fixed bindings even on a
    // build machine where the Radeon/Wine replacement stays inactive.
    #[test]
    #[ignore = "requires the unpacked release or LARP_SHADER_REPLACE"]
    fn packaged_facial_rig_uses_only_user_data_and_the_table_srv() {
        let replacements = super::read(&packaged_dir(), true).expect("read packaged shader replacements");
        let file = replacements.files.get(&super::FACE_RIG).expect("packaged CS_FormulaOperation");
        let mut bindings: Vec<_> = file.bindings
            .iter()
            .map(|b| (b.kind, b.space, b.lower, b.upper, b.structure()))
            .collect();
        bindings.sort_unstable();
        let tables = u32::from(super::SLOT_TABLES);
        assert_eq!(
            bindings,
            [
                (2, super::USER_DATA_SPACE, 0, 0, false),
                (4, super::ROOT_CBV_SPACE, tables, tables, false),
            ]
        );
        assert!(file.views.is_empty() && !file.heap && file.interface.is_none());
    }

    // Packaging checks file names and digests. Also run both actual files
    // through the runtime parser and selector for the system in #894.
    #[test]
    #[ignore = "requires the unpacked Windows release from scripts/build-release.ps1"]
    fn packaged_shadow_variant_for_blackwell_616_92() {
        let dir = packaged_dir();
        let replacements = super::read(&dir, true).expect("read packaged shader replacements");
        let selected = |revision| {
            let umd = (32u64 << 48) | (16u64 << 16) | revision;
            needs_shadow_od(0x10de, false, "NVIDIA GeForce RTX 5060 Ti", || Some(umd))
        };
        let name = "191ecaed66eea3b1.compute.dxil";
        let guarded = replacements.active(SHADOW, selected(1692));
        let normal = replacements.active(SHADOW, selected(2147)).expect("load standard shader");
        assert_eq!(normal.path, dir.join(name));
        // Pin both DXC 1.8.2502.11 release fixtures independently of the
        // selection logic. A stale allowlist must fail the structured case.
        match normal.bytes.len() {
            40_636 => {
                assert_eq!(normal.bytes[4..20], 0x81e6d9bcb4e0885803ea1292e87484a3u128.to_be_bytes());
                assert_eq!(guarded.expect("structured shader").path, normal.path);
                assert_eq!(replacements.identity(selected(1692)), replacements.identity(selected(2147)));
                assert!(replacements.shadow_od.get().is_none());
            }
            173_416 => {
                assert_eq!(normal.bytes[4..20], 0xdb878502998aab18dab0af2f90bd33b4u128.to_be_bytes());
                // v0.6.3 shipped the flat shader without a sidecar. Exercise
                // both that layout and the later guarded package.
                let sidecar = dir.join("nvidia-od").join(name);
                if sidecar.try_exists().unwrap() {
                    let guarded = guarded.expect("load distinct legacy sidecar");
                    assert_eq!(guarded.path, sidecar);
                    assert_eq!(guarded.bytes.len(), 513_544);
                    assert_eq!(guarded.bytes[4..20], 0xbf21455fd9183d724ac2c858e484a221u128.to_be_bytes());
                } else {
                    assert!(guarded.is_none());
                }
                assert_ne!(replacements.identity(selected(1692)), replacements.identity(selected(2147)));
                check_rejected_shadow_variants(&normal.bytes, name);
            }
            // The steadied edge: the drivers above have not compiled its -O3 build
            // yet, so it is no known build and they get the -Od one.
            37_668 => {
                assert_eq!(normal.bytes[4..20], 0x7c238accad5303d284711735eb6c25a8u128.to_be_bytes());
                let guarded = guarded.expect("load the -Od build");
                assert_eq!(guarded.path, dir.join("nvidia-od").join(name));
                assert_eq!(guarded.bytes.len(), 102_428);
                assert_eq!(guarded.bytes[4..20], 0xa046dc28d86df555d17b3eab0603661au128.to_be_bytes());
                assert_ne!(replacements.identity(selected(1692)), replacements.identity(selected(2147)));
            }
            size => panic!("unexpected shadow fixture ({size} bytes), verify compiler version"),
        }
    }

    fn check_rejected_shadow_variants(legacy: &[u8], name: &str) {
        let dir = std::env::temp_dir().join(format!("larp-shadow-{}-{}", std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        std::fs::create_dir(dir.join("nvidia-od")).unwrap();
        std::fs::write(dir.join(name), legacy).unwrap();
        let mut skipped = None;
        for bytes in [None, Some(legacy), Some(&b"not DXIL"[..])] {
            if let Some(data) = bytes {
                std::fs::write(dir.join("nvidia-od").join(name), data).unwrap();
            }
            let files = super::read(&dir, true).unwrap();
            assert!(files.active(SHADOW, true).is_none());
            assert_eq!(files.active(SHADOW, false).unwrap().bytes, legacy);
            let identity = files.identity(true);
            assert_ne!(identity, files.identity(false));
            assert_eq!(*skipped.get_or_insert(identity), identity);
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn test_file(byte: u8) -> File {
        File {
            path: std::env::temp_dir()
                .join(format!("missing-shadow-{}", std::process::id()))
                .join("191ecaed66eea3b1.compute.dxil"),
            bytes: vec![byte],
            digest_set: false,
            bindings: vec![],
            views: vec![],
            heap: false,
            cbvs: Vec::new(),
            srvs: Vec::new(),
            srv_shift_dword: None,
            tsrvs: Vec::new(),
            tsrv_shift_dword: None,
            tuavs: Vec::new(),
            tuav_shift_dword: None,
            interface: None,
        }
    }

    #[test]
    fn replacement_tsrvs_share_one_root_parameter_on_compute_and_graphics() {
        let mut file = test_file(1);
        let text = (0..27).map(|t| format!("{t} 1 {} tex2d\n", 30 - t)).collect::<String>();
        file.tsrvs = super::tsrvs_of(&text).unwrap().1;
        for stage in [larp_shader::HwStage::Cs, larp_shader::HwStage::Ps] {
            let mut host = crate::pipeline::cs_canon::shader(stage, 0);
            file.install_tables(&mut host, super::parse_bundle_tsrvs(Some("1")));
            assert_eq!(host.table_srv_split(), (&[][..], file.tsrvs.as_slice()));
            assert_eq!(host.bundle_range(), Some((0, 27)));
            assert_eq!(host.root_dwords(), 1);

            file.install_tables(&mut host, super::parse_bundle_tsrvs(None));
            assert_eq!(host.table_srv_split(), (file.tsrvs.as_slice(), &[][..]));
            assert_eq!(host.bundle_range(), None);
            assert_eq!(host.root_dwords(), 27);
        }
    }

    #[test]
    fn replacement_tsrv_bundle_switch_matches_the_process_setting() {
        let mut file = test_file(1);
        file.tsrvs = super::tsrvs_of("0 0 5 tex2d\n1 2 3 bufu").unwrap().1;
        let enabled = super::parse_bundle_tsrvs(std::env::var("LARP_REPLACE_TSRV_BUNDLE").ok().as_deref());
        assert_eq!(file.tsrv_bundle(super::bundle_tsrvs()), if enabled { 2 } else { 0 });
    }

    #[test]
    fn replacement_tsrvs_require_a_complete_ordered_range() {
        let mut file = test_file(1);
        let mut host = crate::pipeline::cs_canon::shader(larp_shader::HwStage::Cs, 0);
        for regs in [vec![], vec![0], vec![1, 2], vec![0, 2], vec![0, 2, 1, 3], (0..=255).collect()] {
            file.tsrvs = regs.iter().map(|&t| (t, 0, u32::from(t), 2)).collect();
            host.promoted_bundle = 2; // Discard the translation's layout even with no sidecar.
            file.install_tables(&mut host, true);
            assert_eq!(host.promoted_bundle, 0);
            assert_eq!(host.table_srv_split().0, file.tsrvs);
            assert_eq!(host.root_dwords(), regs.len() as u32);
        }
    }

    #[test]
    fn replacement_bundle_preserves_raw_bias_fields_and_psv_bindings() {
        use crate::pipeline::host::BundlePlan;
        let mut file = test_file(1);
        (file.tsrv_shift_dword, file.tsrvs) =
            super::tsrvs_of("shift 7\n0 1 5 raw\n1 0 9 tex2du\n2 2 6 raw").unwrap();
        file.tuavs = super::tuavs_of("0 2 8 rawu\n1 0 7 buf").unwrap().1;
        file.validate_shifts().unwrap();
        assert_eq!(file.raw_uav_shift_base(), 3);
        let mut host = crate::pipeline::cs_canon::shader(larp_shader::HwStage::Cs, 0);
        file.install_tables(&mut host, true);
        assert_eq!(host.root_dwords(), 2); // One SRV and one UAV table.
        assert_eq!(host.promoted_table_uavs, file.tuavs);
        let (first, count) = host.bundle_range().unwrap();
        let plan = BundlePlan::srvs(4, first, count, host.table_srv_split().1);
        assert_eq!((plan.param, plan.count), (4, 3));
        assert_eq!(plan.entries, [(0, 15, 1, 5, 11), (1, 0xff, 0, 9, 0x82), (2, 13, 2, 6, 11)]);

        let binding = |kind, reg, shape| super::Binding {
            kind, space: larp_shader::emit::PROMOTED_TABLE_SRV_SPACE,
            lower: reg, upper: reg, resource_kind: Some(shape),
        };
        let valid = [binding(4, 0, 11), binding(3, 1, 2), binding(4, 2, 11), binding(7, 0, 11), binding(6, 1, 10)];
        assert!(super::undeclared(&host, &valid).is_none());
        for wrong in [binding(4, 1, 11), binding(3, 1, 10), binding(4, 3, 11)] {
            assert!(super::undeclared(&host, &[wrong]).is_some());
        }
    }

    #[test]
    fn promoted_table_dimensions_must_match_psv_even_for_typed_views() {
        let mut file = test_file(1);
        let binding = |kind, dimension| super::Binding {
            kind, space: larp_shader::emit::PROMOTED_TABLE_SRV_SPACE,
            lower: 0, upper: 0, resource_kind: Some(dimension),
        };
        file.bindings = vec![binding(3, 10), binding(6, 2)];
        file.tsrvs.push((0, 0, 0, 2));
        file.tuavs.push((0, 0, 0, 0x82));
        assert_eq!(file.missing_promotion().unwrap().kind, 3);
        file.tsrvs[0].3 = 0x8a;
        assert!(file.missing_promotion().is_none());
        file.bindings[0] = binding(3, 2);
        assert_eq!(file.missing_promotion().unwrap().kind, 3);
        file.tsrvs[0].3 = 2;
        file.tuavs[0].3 = 7;
        assert_eq!(file.missing_promotion().unwrap().kind, 6);
        file.tuavs[0].3 = 2;
        file.bindings[0] = binding(4, 11);
        assert!(file.missing_promotion().is_some());
        file.tsrvs[0].3 = 11;
        assert!(file.missing_promotion().is_none());
    }

    #[test]
    fn raw_srv_bias_fields_cannot_overlap_or_name_different_dwords() {
        let mut file = test_file(1);
        file.srvs.push((128, 0, 0, 16));
        file.srv_shift_dword = Some(7);
        file.tsrvs.push((15, 0, 1, 11));
        assert!(file.validate_shifts().unwrap_err().contains("same shift bits"));
        file.tsrvs[0].0 = 14;
        assert!(file.validate_shifts().is_ok());
        file.srvs[0].0 = 129;
        assert!(file.validate_shifts().is_err());
        file.tsrvs[0].3 = 2;
        assert!(file.validate_shifts().is_ok());
        file.tsrv_shift_dword = Some(6);
        assert!(file.validate_shifts().unwrap_err().contains("disagree"));
        file.tsrv_shift_dword = Some(7);
        assert!(file.validate_shifts().is_ok());
        file.srvs.clear();
        file.srv_shift_dword = None;
        file.tsrvs[0].3 = 11;
        assert!(file.validate_shifts().is_ok());
        file.tsrv_shift_dword = None;
        assert!(file.validate_shifts().is_err());
    }

    #[test]
    fn bundled_contract_detects_wrong_guest_entries_even_with_the_right_shape() {
        for &(stem, [cbvs, srvs, tsrvs, tuavs]) in super::PROMOTIONS {
            let mut file = test_file(1);
            file.path = format!("{stem}.dxil").into();
            assert!(file.validate_contract().is_err());
            file.cbvs = super::cbvs_of(cbvs).unwrap();
            let (shift, roots) = super::srvs_of(srvs).unwrap();
            file.srv_shift_dword = Some(shift);
            file.srvs = roots;
            (file.tsrv_shift_dword, file.tsrvs) = super::tsrvs_of(tsrvs).unwrap();
            file.tuav_shift_dword = None;
            (file.tuav_shift_dword, file.tuavs) = super::tuavs_of(tuavs).unwrap();
            assert!(file.validate_contract().is_ok());
            file.tsrvs[0].2 += 1;
            assert!(file.validate_contract().is_err());
            assert!(file.validate_sidecars(false).is_ok());
        }
    }

    /// The sky's stair-stepped blocks (#91): a `.tuavs` of v0.7.1 has every register and shape
    /// right, and only the entries exchanged. The executable must not take it.
    #[test]
    fn a_fog_map_left_from_v071_is_refused() {
        let (stem, [cbvs, srvs, tsrvs, _]) =
            super::PROMOTIONS.iter().find(|(stem, _)| *stem == "d9978c76c746d809.compute").unwrap();
        let mut file = test_file(1);
        file.path = format!("{stem}.dxil").into();
        file.cbvs = super::cbvs_of(cbvs).unwrap();
        let (shift, roots) = super::srvs_of(srvs).unwrap();
        (file.srv_shift_dword, file.srvs) = (Some(shift), roots);
        (file.tsrv_shift_dword, file.tsrvs) = super::tsrvs_of(tsrvs).unwrap();
        file.tuavs = [17, 21, 22, 20, 18, 19, 24, 23, 25].into_iter().enumerate().map(|(u, entry)| (u as u8, 1, entry, 2)).collect();
        assert!(file.validate_contract().unwrap_err().contains("differ from the bundled shader"));
        file.tuavs = (0..9).map(|u| (u, 1, 17 + u32::from(u), 2)).collect();
        assert_eq!(file.validate_contract(), Ok(()));
    }

    /// Fog and clouds are put together by two programs on tiles side by side. Whatever table entry
    /// both write has to hold the same kind of thing in both, light in three channels or one
    /// number in four, or their tiles' edges show as blocks (#91). What each output holds is read
    /// from the sources, where it goes from their `.tuavs`.
    #[test]
    fn both_fog_reconstructions_agree_on_what_each_target_holds() {
        #[derive(Debug, PartialEq, Clone, Copy)]
        enum Holds {
            Light,
            Number,
        }
        let targets = |source: &str, tuavs: &str| {
            let registers: std::collections::HashMap<u8, u32> =
                super::tuavs_of(tuavs).unwrap().1.into_iter().map(|(u, slot, entry, _)| (u, u32::from(slot) << 16 | entry)).collect();
            let mut out = std::collections::BTreeMap::new();
            for line in source.lines().map(str::trim) {
                let Some((register, rest)) = line.strip_prefix('u').and_then(|l| l.split_once("[uint2(")) else { continue };
                let Some(value) = rest.split_once("] = float4(").and_then(|(_, v)| v.strip_suffix(");")) else { continue };
                let value: Vec<_> = value.split(", ").collect();
                assert_eq!(value.len(), 4, "{line}");
                let register: u8 = register.parse().unwrap();
                let constant = value.iter().all(|v| !v.starts_with('v'));
                let holds = if value.iter().all(|v| *v == value[0]) { Holds::Number } else { Holds::Light };
                let before = out.insert(registers[&register], (!constant).then_some(holds));
                assert!(before.is_none(), "u{register} and another go to one place");
            }
            out
        };
        macro_rules! fog {
            ($hash:literal, $tuavs:expr) => {
                targets(include_str!(concat!("../../../shaders/replace/", $hash, ".compute.hlsl")), $tuavs)
            };
        }
        let whole_map = include_str!("../../../shaders/replace/d9978c76c746d809.compute.tuavs");
        let whole = fog!("d9978c76c746d809", whole_map);
        let plain = fog!("982f3cccd5c04294", include_str!("../../../shaders/replace/982f3cccd5c04294.compute.tuavs"));
        assert_eq!((whole.len(), plain.len()), (9, 7));
        let differ = |whole: &std::collections::BTreeMap<u32, Option<Holds>>| {
            plain.iter().filter(|(at, held)| held.is_some_and(|held| whole.get(at).is_some_and(|w| w.is_some_and(|w| w != held)))).count()
        };
        assert_eq!(differ(&whole), 0, "{whole:?}\n{plain:?}");
        // What was shipped up to v0.7.1 does not pass.
        let before = "0 1 17 tex2d\n1 1 21 tex2d\n2 1 22 tex2d\n3 1 20 tex2d\n4 1 18 tex2d\n5 1 19 tex2d\n6 1 24 tex2d\n7 1 23 tex2d\n8 1 25 tex2d\n";
        assert_eq!(differ(&fog!("d9978c76c746d809", before)), 4);
    }

    // Over 64 root DWORDs the pipeline would fall back to a slow layout.
    #[test]
    fn coloured_shadow_fits_the_root_signature() {
        let (_, [cbvs, srvs, tsrvs, tuavs]) =
            super::PROMOTIONS.iter().find(|(stem, _)| *stem == "ab5455fc6abb804f.compute").unwrap();
        let views = super::cbvs_of(cbvs).unwrap().len() + super::srvs_of(srvs).unwrap().1.len();
        assert!(!super::tuavs_of(tuavs).unwrap().1.is_empty());
        // Twelve of user data, the list of table 1's views, one table for the UAVs.
        let dwords = 12 + 1 + 1 + 2 * views + super::tsrvs_of(tsrvs).unwrap().1.len();
        assert!(dwords <= larp_shader::emit::ROOT_SIGNATURE_DWORDS as usize, "{dwords}");
    }

    #[test]
    fn bundled_sidecars_must_match_in_both_directions() {
        let mut file = test_file(1);
        file.cbvs.push((128, 0, 0));
        assert!(file.validate_sidecars(true).is_err());
        assert!(file.validate_sidecars(false).is_ok());
        file.cbvs.clear();
        file.bindings.push(super::Binding {
            kind: 4, space: super::ROOT_CBV_SPACE, lower: 248, upper: 248,
            resource_kind: Some(super::KIND_STRUCTURE),
        });
        assert!(file.validate_sidecars(true).is_err());
        file.views.push(super::View { k: 0, slot: 1, dword: 8, positions: false });
        assert!(file.validate_sidecars(true).is_ok());
        file.views[0].k = 1;
        assert!(file.validate_sidecars(true).is_err());
    }

    #[test]
    fn shadow_lookup_and_manifest_use_only_the_selected_variant() {
        let file = test_file;
        let pixel = (SHADOW.0, "pixel");
        let other = (ReplacementHash(42), "compute");
        let folder = |base, od: Option<u8>| Replacements {
            files: [(SHADOW, file(base)), (pixel, file(3)), (other, file(4))].into(),
            shadow_od: od.map_or_else(OnceLock::new, |byte| OnceLock::from(Some(file(byte)))),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        let mut portable = folder(1, None);
        let without_face = portable.identity(false);
        portable.files.insert(super::FACE_RIG, file(9));
        assert_eq!(
            portable.identity(false) != without_face,
            portable.active(super::FACE_RIG, false).is_some()
        );
        for edge in [0xab54_55fc_6abb_804f, 0x922e_1d0e_e1e1_9a85, 0xbe6c_e5d8_49d5_1127].map(|hash| (ReplacementHash(hash), "compute")) {
            let mut translated = folder(1, None);
            translated.files.insert(edge, file(5));
            assert_eq!(translated.active(edge, false).unwrap().bytes, [5]);
            assert!(translated.active(edge, true).is_none(), "{:016x}", edge.0.0);
            assert_eq!(translated.identity(true), folder(1, None).identity(true));
        }
        let mut structured = folder(1, None);
        let base = structured.files.get_mut(&SHADOW).unwrap();
        base.bytes.resize(40_636, 0);
        base.bytes[4..20].copy_from_slice(&0x81e6d9bcb4e0885803ea1292e87484a3u128.to_be_bytes());
        assert!(std::ptr::eq(
            structured.active(SHADOW, true).unwrap(),
            structured.active(SHADOW, false).unwrap()
        ));
        assert_eq!(structured.identity(true), structured.identity(false));
        assert!(structured.shadow_od.get().is_none());
        structured.files.get_mut(&SHADOW).unwrap().bytes[4] ^= 1;
        assert!(structured.active(SHADOW, true).is_none());
        assert_ne!(structured.identity(true), structured.identity(false));

        let ready = folder(1, Some(2));
        let missing = folder(1, None);
        assert_eq!(ready.active(SHADOW, false).unwrap().bytes, [1]);
        assert_eq!(ready.active(SHADOW, true).unwrap().bytes, [2]);
        assert_eq!(ready.active(pixel, true).unwrap().bytes, [3]);
        assert_eq!(ready.active(other, true).unwrap().bytes, [4]);
        assert_eq!(missing.active(SHADOW, false).unwrap().bytes, [1]);
        assert_eq!(ready.identity(false), missing.identity(false));
        assert!(missing.shadow_od.get().is_none());
        assert!(missing.active(SHADOW, true).is_none());
        assert!(matches!(missing.shadow_od.get(), Some(None)));
        assert_ne!(ready.identity(true), ready.identity(false));
        assert_ne!(ready.identity(true), missing.identity(true));
        assert_ne!(missing.identity(true), missing.identity(false));
        assert_eq!(ready.identity(true), folder(5, Some(2)).identity(true));
        assert_ne!(ready.identity(true), folder(1, Some(5)).identity(true));
    }

    #[test]
    fn retired_replacements_match_whole_names_only() {
        assert!(retired("adc5c689b0552cc2.mesh.dxil"));
        assert!(retired("b7a81f5b96f4ca93.mesh.views"));
        assert!(retired("6697dff15287e544.compute.dxil"));
        assert!(!retired("6697dff15287e544.pixel.dxil"));
        assert!(retired("5630e9f88a7bf24d.pixel.dxil"));
        assert!(retired("5630e9f88a7bf24d.pixel.cbvs"));
        assert!(!retired("5630e9f88a7bf24d.compute.dxil"));
        assert!(!retired("adc5c689b0552cc2.meshx.dxil"));
        assert!(!retired("adc5c689b0552cc2.pixel.dxil"));
        assert!(!retired("0000caed66eea3b1.compute.dxil"));
    }

    #[test]
    fn replacement_hash_preserves_the_filename_format() {
        let (hash, stage, _) = key("0000caed66eea3b1.compute.dxil", ".dxil").unwrap();
        assert_eq!(hash, ReplacementHash(0x0000_caed_66ee_a3b1));
        assert_eq!(hash.to_string(), "0000caed66eea3b1");
        assert_eq!(stage, "compute");
        for invalid in ["0000CAED66EEA3B1", "0000caed66eea3", "0000caed66eea3bZ"] {
            assert!(ReplacementHash::parse(invalid).is_none());
        }
    }

    #[test]
    fn a_tuavs_sidecar_declares_table_uavs() {
        let text = "# outputs\nshift 7\n0 1 16 tex2d\n1 1 17 tex2du # packed\n\n2 0 3 tex3d\n3 1 20 tex2darray\n4 0 5 buf\n5 0 6 bufu\n6 0 7 raw\n7 0 8 rawu\n";
        assert_eq!(
            super::tuavs_of(text),
            Ok((
                Some(7),
                vec![
                    (0, 1, 16, 2),
                    (1, 1, 17, 0x82),
                    (2, 0, 3, 4),
                    (3, 1, 20, 7),
                    (4, 0, 5, 10),
                    (5, 0, 6, 0x8a),
                    (6, 0, 7, 11),
                    (7, 0, 8, 0x8b),
                ]
            ))
        );
        for bad in [
            "",
            "# nothing\n",
            "0 1 16",
            "0 1 16 texcube",
            "16 1 16 raw",
            "16 1 16 rawu",
            "shift 32\n0 1 16 raw",
            "shift 7\nshift 8\n0 1 16 raw",
            "256 1 16 tex2d",
            "0 1 16 tex2d\n0 1 17 tex2d",
            "u0 1 16 tex2d",
        ] {
            assert!(super::tuavs_of(bad).is_err(), "{bad:?}");
        }
        let lines = |n: u32| (0..n).map(|k| format!("{k} 1 {k} tex2d\n")).collect::<String>();
        assert_eq!(super::tuavs_of(&lines(16)).map(|(_, v)| v.len()), Ok(16));
        assert!(super::tuavs_of(&lines(17)).is_err());
    }

    /// Wave 12B: a raw shadow version runs under the host pipeline's own root signature, so it is
    /// taken only where its program runs as it was made beside (the replacement, or for the sun's
    /// two blurs the translation) and only binds what that host declares.
    #[test]
    fn a_raw_version_binds_a_subset_of_its_programs_host() {
        use larp_shader::emit::{HostShader, SLOT_SHIFTS, SLOT_TABLES};
        let host = HostShader {
            stage: larp_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data: vec![super::UserData { index: 0, slot: 0, root: super::RootType::Constants, dword: 0 }],
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: vec![SLOT_TABLES, SLOT_SHIFTS],
            root_uavs: Vec::new(),
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            promoted_srvs: Vec::new(),
            promoted_table_srvs: Vec::new(),
            promoted_bundle: 0,
            promoted_samplers: Vec::new(),
            promoted_table_uavs: Vec::new(),
            raw_uav_shift_base: 0,
            packed_shifts: false,
        };
        let srv = |t: u8| super::Binding {
            kind: 4, space: super::ROOT_CBV_SPACE, lower: u32::from(t), upper: u32::from(t), resource_kind: Some(11),
        };
        let user = super::Binding { kind: 2, space: super::USER_DATA_SPACE, lower: 0, upper: 0, resource_kind: None };
        let version = |replaced, bindings: Vec<super::Binding>| {
            let mut file = test_file(7);
            file.bindings = bindings;
            super::RawVersion { file, replaced }
        };
        // No raw version: the program itself serves both ways.
        assert_eq!(super::raw_pick(None, &host, true), Ok(None));
        // Within the host's interface: taken, as made beside its program.
        let fits = version(true, vec![user, srv(SLOT_TABLES), srv(SLOT_SHIFTS)]);
        assert_eq!(super::raw_pick(Some(&fits), &host, true), Ok(Some(&[7u8][..])));
        assert!(super::raw_pick(Some(&fits), &host, false).is_err(), "the translation in the replacement's place");
        let blur = version(false, vec![user, srv(SLOT_TABLES)]);
        assert!(super::raw_pick(Some(&blur), &host, false).is_ok_and(|code| code.is_some()));
        assert!(super::raw_pick(Some(&blur), &host, true).is_err(), "a replacement where none was");
        // A structure the host does not bind refuses it (and its group stays as before).
        let more = version(true, vec![user, srv(SLOT_TABLES), srv(larp_shader::emit::sites::SLOT_RTAS + 1)]);
        let why = super::raw_pick(Some(&more), &host, true).unwrap_err();
        assert!(why.contains("not bound for it"), "{why}");
    }

    #[test]
    fn a_typed_uav_binds_only_at_a_declared_table_uav() {
        use larp_shader::emit::{HostShader, PROMOTED_TABLE_SRV_SPACE};
        let host = HostShader {
            stage: larp_shader::HwStage::Cs,
            dxil: Vec::new(),
            user_data: Vec::new(),
            samplers: Vec::new(),
            static_samplers: Vec::new(),
            root_cbvs: Vec::new(),
            root_srvs: Vec::new(),
            root_uavs: vec![5],
            root_indexed_views: Vec::new(),
            half_views: Vec::new(),
            half_accesses: 0,
            lds_meetings: [0; 2],
            constant_reads: Vec::new(),
            slot_views: Vec::new(),
            promoted_cbvs: Vec::new(),
            promoted_srvs: Vec::new(),
            promoted_table_srvs: vec![(0, 0, 3, 2)],
            promoted_bundle: 0,
            promoted_samplers: Vec::new(),
            promoted_table_uavs: vec![(0, 1, 16, 2), (2, 1, 18, 2)],
            raw_uav_shift_base: 0,
            packed_shifts: false,
        };
        let binding = |kind, space| super::Binding { kind, space, lower: 0, upper: 0, resource_kind: Some(2) };
        let typed_uav = binding(6, PROMOTED_TABLE_SRV_SPACE);
        assert!(super::declared(&host, &typed_uav, 0));
        assert!(super::declared(&host, &typed_uav, 2));
        assert!(!super::declared(&host, &typed_uav, 1));
        assert!(!super::declared(&host, &binding(6, super::ROOT_CBV_SPACE), 0));
        assert!(!super::declared(&host, &binding(7, PROMOTED_TABLE_SRV_SPACE), 0));
        assert!(super::declared(&host, &binding(3, PROMOTED_TABLE_SRV_SPACE), 0));
        assert!(!super::declared(&host, &binding(3, PROMOTED_TABLE_SRV_SPACE), 2));
        for kind in [3, 6] {
            let wrong = super::Binding { resource_kind: Some(10), ..binding(kind, PROMOTED_TABLE_SRV_SPACE) };
            assert!(!super::declared(&host, &wrong, 0));
        }
    }

    #[test]
    fn promoted_replacements_bypass_cleanly_when_disabled_and_repo_sidecars_parse() {
        let promoted_key = (ReplacementHash(0x2dc3_64df_5d32_78b8), "compute");
        let plain_key = (ReplacementHash(0x1111_2222_3333_4444), "compute");
        let make_file = |name: &str, cbvs: Vec<(u8, u8, u32)>, tuavs: Vec<(u8, u8, u32, u8)>| super::File {
            path: std::path::PathBuf::from(name),
            bytes: vec![1],
            digest_set: false,
            bindings: Vec::new(),
            views: Vec::new(),
            interface: None,
            heap: false,
            cbvs,
            srvs: Vec::new(),
            srv_shift_dword: None,
            tsrvs: Vec::new(),
            tsrv_shift_dword: None,
            tuavs,
            tuav_shift_dword: None,
        };
        let mut promoted_file = make_file("2dc364df5d3278b8.compute.dxil", vec![(128, 0, 0)], Vec::new());
        let plain_file = make_file("1111222233334444.compute.dxil", Vec::new(), Vec::new());
        let tuav_file = make_file("2dc364df5d3278b8.compute.dxil", Vec::new(), vec![(0, 1, 16, 2)]);
        // A nonempty sidecar covering only the first register is still incomplete.
        promoted_file.bindings.push(super::Binding { kind: 2, space: 1, lower: 128, upper: 129, resource_kind: None });
        assert!(promoted_file.missing_promotion().is_some());
        promoted_file.cbvs.push((129, 0, 1));
        assert!(promoted_file.missing_promotion().is_none());
        assert!(promoted_file.uses_promoted_bindings());
        assert!(!plain_file.uses_promoted_bindings());
        assert!(tuav_file.uses_promoted_bindings());

        let folder = Replacements {
            files: std::collections::HashMap::from([(promoted_key, promoted_file), (plain_key, plain_file)]),
            shadow_od: OnceLock::new(),
            skipped: Vec::new(),
            half_product: OnceLock::new(),
        };
        // With promotions disabled on this thread, the promoted replacement is cleanly
        // bypassed (`None`, zero refusals) while non-promoted replacements stay active.
        larp_shader::emit::with_promote_cbvs_disabled(|| {
            assert!(folder.active(promoted_key, false).is_none());
            assert!(folder.active(plain_key, false).is_some());
        });
        // With promotions enabled (unless `LARP_PROMOTE_BINDINGS=0` in process env), active matches flag.
        assert_eq!(
            folder.active(promoted_key, false).is_some(),
            larp_shader::emit::promote_bindings_enabled()
        );

        // Validate all sidecar files for the 10 full-promoted replacements in `shaders/replace/`.
        let replace_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shaders/replace");
        for hash in [
            "117143a278e9a631",
            "2dc364df5d3278b8",
            "34fb51b8a0312e82",
            "488b12f581b37bfc",
            "731a39171b568298",
            "8cb27ccf2d50c606",
            "922e1d0ee1e19a85",
            "940c2635dc1312f4",
            "be6ce5d849d51127",
            "f0c91b4d2578f5bf",
        ] {
            let cbvs = super::read_cbvs(&replace_dir.join(format!("{hash}.compute.cbvs")))
                .unwrap_or_else(|e| panic!("{hash}.cbvs: {e}"));
            let (_, srvs) = super::read_srvs(&replace_dir.join(format!("{hash}.compute.srvs")))
                .unwrap_or_else(|e| panic!("{hash}.srvs: {e}"));
            let (_, tsrvs) = super::read_tsrvs(&replace_dir.join(format!("{hash}.compute.tsrvs")))
                .unwrap_or_else(|e| panic!("{hash}.tsrvs: {e}"));
            let (_, tuavs) = super::read_tuavs(&replace_dir.join(format!("{hash}.compute.tuavs")))
                .unwrap_or_else(|e| panic!("{hash}.tuavs: {e}"));
            assert!(!cbvs.is_empty() && !srvs.is_empty() && !tsrvs.is_empty() && !tuavs.is_empty());
        }
        // Also validate 11bbed94ee7a3243 (.cbvs + .tsrvs only).
        let cbvs = super::read_cbvs(&replace_dir.join("11bbed94ee7a3243.compute.cbvs")).unwrap();
        let (_, tsrvs) = super::read_tsrvs(&replace_dir.join("11bbed94ee7a3243.compute.tsrvs")).unwrap();
        assert!(!cbvs.is_empty() && !tsrvs.is_empty());
    }
}

#[cfg(test)]
mod beer_skip_tests {
    #[test]
    fn beer_skips_the_material_replacement_once() {
        let mut skipped = vec![0x1, super::BEER_MATERIAL];
        super::skip_for_beer(&mut skipped);
        assert_eq!(skipped, vec![0x1, super::BEER_MATERIAL]);
        let mut none = Vec::new();
        super::skip_for_beer(&mut none);
        assert_eq!(none, vec![0xf0c9_1b4d_2578_f5bf]);
    }
}
