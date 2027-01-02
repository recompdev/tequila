//! DXIL emission (decision 0003, step 3): a console vertex, pixel, compute
//! or mesh shader as a PC DXIL container (SM 6.6) that host D3D12 accepts.
//! Compute shaders keep the console's thread-group size; one that depends
//! on the lane layout (cross-lane operations) declares the console's wave
//! size (`WaveSize`), so the host device must support it.
//!
//! What the host binds for a translated shader ([`HostShader`]):
//!
//! * **User data** at `b0, space 0` (32-bit root constants or a constant
//!   buffer, per stage): dword `index` holds a root parameter's value, as
//!   [`UserData`] lists. A root-constant dword is the constant. A view
//!   table (CBV/SRV/UAV) is the byte offset of its list in
//!   `t<`[`SLOT_TABLES`]`>` times 8 (below); a sampler table is the byte
//!   offset of its first descriptor in its heap, the descriptor index times
//!   16 (the console's descriptor size). The code adds offsets in the
//!   console's units (32 bytes a view descriptor, 16 a sampler). The heap
//!   bases of dynamic resources are 0 and not listed.
//! * **Descriptors** through SM 6.6 `ResourceDescriptorHeap[]` and
//!   `SamplerDescriptorHeap[]`. The root signature needs
//!   `CBV_SRV_UAV_HEAP_DIRECTLY_INDEXED` and `SAMPLER_HEAP_DIRECTLY_INDEXED`.
//!   - A view descriptor loaded through a root parameter of type `Table` is
//!     the view at the heap slot the host wrote in dword (address / 32) of
//!     the raw buffer `t<`[`SLOT_TABLES`]`>` in [`ROOT_CBV_SPACE`] (listed
//!     in [`HostShader::root_srvs`]): the stage's lists of host view slots,
//!     one per view table.
//!   - A table's constant view is no descriptor of its own: the dword of
//!     its list says where its constants lie, in the raw view of the title
//!     memory the card reads in place ([`heap_view_slot`], by offset:
//!     [`CONSTANTS_IN_HEAP`]) or at the start of a raw view the host made
//!     for them, and the scalar loads of the console code read raw bytes
//!     there.
//!   - A sampler descriptor through a table, and any descriptor through the
//!     heap itself (root types `ResourceHeap`, `SamplerHeap`: an index the
//!     program computes), is at the index the console address gives: the
//!     host heaps keep the title's order for the title's own slots. A
//!     computed view index is clamped to [`view_title_limit`], the null
//!     slot that ends the title's slots in the host heap.
//! * **Immediate samplers** as static samplers `s<n>, space 0`, `n` the
//!   position in [`HostShader::samplers`] (the console sampler words) and
//!   [`HostShader::static_samplers`] (the same decoded into a D3D12 static
//!   sampler description). Comparison sampling: an
//!   immediate sampler it uses has a comparison filter there (bit 0x80);
//!   a heap sampler it uses must be a comparison sampler on the host.
//! * **Root CBVs and root SRVs** (raw buffers) as root descriptors
//!   `b<i>` / `t<i>` in [`ROOT_CBV_SPACE`], `i` the title's root parameter
//!   index ([`HostShader::root_cbvs`], [`HostShader::root_srvs`]); the
//!   address the title sets is the buffer's.
//! * **Vertex fetch**. The title's mesh and
//!   vertex programs fetch vertices themselves with typed-format loads
//!   (`tbuffer_load_format_*`): the format (8_8_8_8 unorm, 16_16 snorm,
//!   2_10_10_10 unorm, 8_8_8_8 and 16_16_16_16 uint...) is in the
//!   instruction, so the translation reads raw bytes and converts them
//!   itself. Their descriptors are built around a root SRV (stride 1, no
//!   record limit): the host binds the root SRV `t<slot>` above with the
//!   address the title sets, nothing more. The vertex index, the stride
//!   and the attribute offset are the shader's own arithmetic on data in
//!   that buffer (per-stream headers), not descriptor fields.
//! * **Buffer views in the heap** are declared by how the shader reads
//!   them: raw (ByteAddressBuffer) for dword loads and stores, atomics and
//!   typed-format loads without an index; structured with the used-resource
//!   entry's stride when indexed; typed with four 32-bit float channels for
//!   `buffer_load_format_*` and `buffer_store_format_*`. The host's view at
//!   that index must be of that kind and start at the console descriptor's
//!   base address (raw: `R32_TYPELESS` with the raw flag), whatever kind the
//!   title's view description says. Typed-format loads from heap
//!   descriptors (1,024 world compute programs, ray-tracing material
//!   resolves) read raw views this way.
//!
//! * **Texture atomics** use a scalar integer UAV. The host binds R32_UINT
//!   for 32-bit operations and R32G32_UINT for 64-bit operations. The latter
//!   require SM 6.6 atomic support on typed and descriptor-heap resources.
//!
//! Entry points: [`translate`] (container bytes as the title passes them
//! at pipeline creation → [`HostShader`]), [`emit`] (the same with the
//! earlier stages already run). The root constants of each stage must
//! cover [`HostShader::user_data_dwords`]. Stability: these types and the
//! binding scheme are what pipeline creation builds on; changes are
//! announced.
//! * **Signatures** as the console container has them (same semantics,
//!   registers and masks), so the input layout and stage linking are the
//!   title's; pixel outputs are plain 32-bit values.
//! * **Mesh shaders** ([`HwStage::Ms`], `ms_6_6`): user data and
//!   descriptors as above (the root constants visible to the mesh stage);
//!   the pipeline is a mesh pipeline (pipeline-state stream, no input
//!   layout) with the title's pixel shader. The thread group is the
//!   console's in lanes (`[numthreads]` in the DXIL), the vertex and
//!   primitive maxima its own, triangles only, no wave size required. The
//!   console numbers groups in x only: the draw path passes the title's
//!   count as `DispatchMesh(x, 1, 1)`. Per-primitive outputs (`PSG1`) are
//!   the console's, without `SV_PrimitiveID` and `SV_CullPrimitive` (the
//!   console never exports them).
//! * **Rectangle lists** ([`rect_list_gs`], `gs_6_6`): the console draws a
//!   rectangle from three vertices; the host has no such topology. A
//!   pipeline the title makes for rectangles (topology type 19) gets a
//!   geometry shader of ours between the translated vertex and pixel
//!   shaders and draws triangle lists with the title's own vertex counts.
//!   It binds nothing.

mod abi;
mod alike;
mod bitcode;
/// The wave-wide retry of SCC joined behind a per-lane skip, by thread-group size.
#[cfg(test)]
mod widen_tests;
#[cfg(test)]
mod partial_wave_tests;
#[cfg(test)]
mod buffer_tests;
pub(crate) mod by_hash;
pub use by_hash::{classifier_uint, code_key, ruled, rules_for, switched_off, without_rules};
pub use by_hash::{RR_RAW, RrRaw, rr_raw};
pub use by_hash::{
    RT_OPAQUE_SPATIAL_FILTER, RT_OPAQUE_SPATIAL_FILTER_STD, RT_OPAQUE_TEMPORAL_RESOLVE, latch_rr_shader_gate,
    parse_rr_rt_blend, rr_rt_blend_excluded_hashes, rr_rt_blend_excluded_hashes_for, rr_rt_blend_for,
    rr_shader_gate,
};
pub mod sites;
pub(crate) mod const_fold;
mod container;
mod counted;
mod f16native;
#[allow(dead_code)]
pub mod hdr_join;
mod join;
pub use hdr_join::set_ui_blit as set_reno4_ui;
#[cfg(feature = "host")]
pub mod host;
mod interphigh;
mod lower;
mod made;
mod meshexact;
mod own_bits;
mod postfx;
pub use postfx::{Strips, postfx_strips_for, with_postfx_strips};
mod rect;
mod sampler;
#[allow(dead_code)]
pub mod store_provenance;
pub(crate) mod tile_balance;
mod shader;
mod threading;
pub mod validator;
mod wave;

use crate::dxbc::{Container, FourCC};
use crate::native::{HwStage, NativeProgram, RootType};
use crate::{ShaderError, io, ir, resource, structure};

pub use sampler::StaticSampler;
pub use lower::{
    host_float_bits, host_max_wave, host_uses_wave32, set_host_max_wave, host_nvidia,
    set_host_nvidia, promote_bindings_enabled, root_budget_guard, with_promote_cbvs_disabled,
};
pub use lower::{bvh_fences_enabled, coherent_views_enabled, heap_first_lane_enabled, host_is_amd, set_host_amd};
pub use lower::{host_is_rdna2, set_host_rdna2};
pub use lower::{ray_query_stub, set_ray_query_stub};
// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later (RDNA#164).
pub use lower::{host_on_wine, set_host_wine, set_lane_picks_checked};
pub use bitcode::join_edges_enabled;
pub use rect::rect_list_gs;
pub use shader::{
    BYTES_IN_HEAP, CONSTANTS_IN_HEAP, CONSTANTS_REACH, MEMORY_FAULTS, MEMORY_PAGES,
    PROMOTED_CBV_BASE, PROMOTED_SRV_BASE, PROMOTED_TABLE_SRV_SPACE, ROOT_CBV_SPACE,
    SAMPLER_SPACE, SHIFT_PACK_SHIFT, SLOT_FAULTS, SLOT_MEMORY, SHIFT_STRUCTURE, SLOT_SHIFTS,
    SLOT_STRIDES, SLOT_STRIDES_COUNT, SLOT_STRIDE_CBV, SLOT_TABLES, TABLE_SLOT_MASK,
    USER_DATA_SPACE, USER_GROUP_BASE, USER_MEMORY_BASE, USER_PROMOTED_SRV_SHIFTS,
    USER_QUAD_MASK, USER_ZERO, USER_VIEW_ADDRESS, USER_VIEW_BIAS, VIEW_INTEGER, VIEW_SIGNED,
    VIEW_STRIDE_BITS, declares_layer_constants, heap_view_slot, set_view_heap_limit,
    set_view_title_limit, view_heap_limit, view_title_limit,
};
pub use shader::{LOOP_REPORT_ENTRIES, loop_report_read, loop_report_slot};
pub use meshexact::{MeshExact, mesh_exact, mesh_exact_setting, summary as mesh_exact_summary};
pub use f16native::{
    F16Native, f16_native, f16_native_live, f16_native_setting,
    program_lines as f16_native_programs, summary as f16_native_summary,
};
pub use interphigh::{
    InterpHigh, interp_high_half, interp_high_half_setting, summary as interp_high_half_summary,
};
pub use shader::{MESH_REPORT_BUCKETS, MESH_REPORT_DWORDS, mesh_report_cell, mesh_report_slot};

/// The loop limit without an override: 2^20.
pub const DEFAULT_LOOP_LIMIT: u32 = lower::LOOP_LIMIT;

/// The iteration count after which a translated loop is left, per lane and
/// per entry into the loop: [`DEFAULT_LOOP_LIMIT`].
///
/// With the `diagnostics` feature, `LARP_SHADER_LOOP_LIMIT` (decimal or
/// `0x` hex, at least 1) sets it instead. A loop that hits the limit in
/// every lane of a full-screen pass still runs for seconds (2^20 times a
/// 4K screen is about 10^13 iterations); a much lower limit shows whether
/// such loops are what makes a frame slow. The value is part of the
/// translation, so the shader cache must key on it (`larp-gpu`'s does).
pub fn loop_limit() -> u32 {
    static LIMIT: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LIMIT.get_or_init(|| {
        if cfg!(feature = "diagnostics") {
            parse_loop_limit(std::env::var("LARP_SHADER_LOOP_LIMIT").ok().as_deref())
        } else {
            lower::LOOP_LIMIT
        }
    })
}

/// Whether a lane stopped by the iteration limit ([`loop_limit`]) says so:
/// with the `diagnostics` feature and `LARP_LOOP_REPORT` set (not `0`),
/// the back edge that stops it stores the program's hash and the loop
/// header's console offset into the host's report buffer
/// ([`loop_report_slot`], `shader::Shader::report_loop`), and the host says
/// each loop once (`larp-gpu`'s `loopreport`). So one run names every
/// program whose loop ends at the limit and not by its own test: a
/// translation that does not end (a value two host waves do not share), or
/// a count read from data the host has not got. The store changes the
/// translation, so the switch is part of the shader cache's key
/// ([`crate::SWITCHES`]); a pixel program with it writes a view, which the
/// card may run without early depth tests.
pub fn loop_report() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        cfg!(feature = "diagnostics") && std::env::var_os("LARP_LOOP_REPORT").is_some_and(|v| v != "0")
    })
}

/// Use the host's float multiply for the legacy multiply family.
const FAST_MUL_LEGACY: u32 = 256;

/// Enable LLVM/DXIL fast-math flags (`fast`) on f32 arithmetic and lower
/// f32/f16 max/min, med3, fract, f32-to-f16, and mad/mac to direct hardware
/// DXIL intrinsics instead of multi-instruction NaN/signed-zero/software
/// emulations.
pub(crate) const FAST_FP: u32 = 512;

/// In a program with a float class check, keep the exact legacy multiply
/// only where a class check, an ordered or unordered compare, or a strict
/// output can read the product (its backward cone), and take the host
/// multiply elsewhere as programs without a check do.
pub(crate) const CLASS_CONE_MUL: u32 = 16384;

static RX_9000: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

// VGLALALA, vodka-rdna #76. Keep v0.7.0's default pass mask on the
// reported RX 9070 and 9060 families. Don't infer it for unknown PCI IDs.
fn rx_9000_device(vendor: u32, device: u32) -> bool {
    vendor == 0x1002 && matches!(device, 0x7550 | 0x7590)
}

/// Record the selected adapter before preparation or gameplay creates a cache key.
pub fn set_host_rx_9000(vendor: u32, device: u32) -> bool {
    let selected = rx_9000_device(vendor, device);
    RX_9000.store(selected, std::sync::atomic::Ordering::Relaxed);
    selected
}

/// Whether [`set_host_rx_9000`] selected an RX 9070 / 9060 family adapter.
pub fn host_rx_9000() -> bool {
    RX_9000.load(std::sync::atomic::Ordering::Relaxed)
}

pub use key::{EffectiveSettings, TranslatorFacts, effective_settings, settings_hash, translator_facts};

/// Process-wide translation inputs: everything outside a program's container, its rules by
/// hash and its screen-effect strips that can change its translation, as one snapshot the
/// shader cache keys every kept translation on (`larp-gpu` `shader_cache`, together with the
/// translator's sources). Per-call scopes (forced wave32, unpromoted bindings, lane pairs,
/// postfx strips) never enter it: the cache keys those per variant and per program.
///
/// Adapted from VODKA v0.8.1 `crates/larp-shader/src/emit/key.rs` (skuza-oss/vodka `fca2777`,
/// `EffectiveSettings` / `TranslatorFacts`; manifest framework by ka1qux / Clancy),
/// GPL-3.0-or-later.
pub mod key {
    use std::ffi::OsString;

    /// Switches a translation reads that [`crate::SWITCHES`] does not list. Their raw values
    /// enter [`EffectiveSettings`] only when set, so a default run's key does not depend on
    /// this list; their effective values are keyed as well where they have one
    /// ([`EffectiveSettings::float_bits`], [`EffectiveSettings::shader_opt`],
    /// [`EffectiveSettings::kills`]).
    pub const LATER_SWITCHES: &[&str] = &[
        "LARP_AMD_FAST_FP",
        "LARP_CHROMATIC_ABERRATION",
        "LARP_CUBE_ARRAYS",
        "LARP_HAIR_SHADOWS",
        "LARP_HOST_FLOAT",
        "LARP_KILLS_GO_ON",
        "LARP_LOAD_VEC_STALE",
        "LARP_LOCAL_WAVE_BODY",
        "LARP_OPT_BISECT",
        "LARP_RENODX",
        "LARP_SHADER_PROFILES",
        "LARP_SITES_LOCAL_ONLY",
        "LARP_TILED_SHADOWS",
        "LARP_TILED_SHADOWS_OPEN",
        "LARP_WATER_TAPS",
    ];

    /// What the host told the translator through the `set_host_*` and `set_view_*` setters.
    /// Cheap to read (atomics only): the cache compares it on every lookup and takes a new
    /// [`EffectiveSettings`] snapshot when it moved, so no setter has to announce itself.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct TranslatorFacts {
        pub max_wave: u32,
        pub amd: bool,
        pub wine: bool,
        pub rdna2: bool,
        pub rx9000: bool,
        pub nvidia: bool,
        pub blackwell: bool,
        pub native_16bit: bool,
        pub view_heap: u32,
        pub view_title: u32,
    }

    impl TranslatorFacts {
        /// Whether the host runs waves of 32 (its widest wave), whatever scope asks.
        pub fn wave32(&self) -> bool {
            self.max_wave == 32
        }
    }

    /// The host facts as the setters left them.
    pub fn translator_facts() -> TranslatorFacts {
        TranslatorFacts {
            max_wave: super::lower::host_max_wave(),
            amd: super::lower::host_is_amd(),
            wine: super::lower::host_on_wine(),
            rdna2: super::lower::host_is_rdna2(),
            rx9000: super::host_rx_9000(),
            nvidia: super::lower::host_nvidia(),
            blackwell: super::host_blackwell(),
            native_16bit: super::host_native_16bit(),
            view_heap: super::shader::view_heap_limit(),
            view_title: super::shader::view_title_limit(),
        }
    }

    /// The process-wide settings a translation runs with: the host facts, the effective
    /// values derived from them and the environment, and the raw switches.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub struct EffectiveSettings {
        pub facts: TranslatorFacts,
        pub float_bits: u32,
        pub loop_limit: u32,
        pub loop_report: bool,
        pub shader_opt: u32,
        pub plain_ints: bool,
        pub classifier_uint: bool,
        pub coherent_views: bool,
        pub bvh_fences: bool,
        pub heap_first_lane: bool,
        pub root_budget_guard: bool,
        pub no_live_quads: bool,
        pub join_edges: bool,
        pub kills: Option<String>,
        pub switches: Vec<(&'static str, Option<OsString>)>,
        pub later: Vec<(&'static str, OsString)>,
        /// Digest of the `LARP_SHADER_PROFILES=@file` contents (and whether it was readable).
        pub profile_file: Option<[u8; 32]>,
    }

    /// A consistent snapshot: retaken when a setter moved the facts while it was read.
    pub fn effective_settings() -> EffectiveSettings {
        loop {
            let facts = translator_facts();
            let s = EffectiveSettings {
                facts,
                float_bits: super::lower::host_float_bits(),
                loop_limit: super::loop_limit(),
                loop_report: super::loop_report(),
                shader_opt: super::shader_opt(),
                plain_ints: super::lower::plain_ints_enabled(),
                classifier_uint: super::by_hash::classifier_uint(),
                coherent_views: super::lower::coherent_views_enabled(),
                bvh_fences: super::lower::bvh_fences_enabled(),
                heap_first_lane: super::lower::heap_first_lane_enabled(),
                root_budget_guard: super::lower::root_budget_guard(),
                no_live_quads: super::no_live_quads(),
                join_edges: super::bitcode::join_edges_enabled(),
                kills: super::kills_go_on_key(),
                switches: crate::SWITCHES.iter().map(|&name| (name, std::env::var_os(name))).collect(),
                later: LATER_SWITCHES
                    .iter()
                    .filter_map(|&name| std::env::var_os(name).map(|v| (name, v)))
                    .collect(),
                profile_file: profile_file_digest(),
            };
            if translator_facts() == facts {
                return s;
            }
        }
    }

    /// `LARP_SHADER_PROFILES=@path` names a file whose rules `by_hash` reads: its contents,
    /// not only its name, select the profiles, so they are keyed (a failed read included).
    fn profile_file_digest() -> Option<[u8; 32]> {
        let value = std::env::var("LARP_SHADER_PROFILES").ok()?;
        let path = value.trim().strip_prefix('@')?;
        let read = std::fs::read_to_string(path);
        let mut hash = blake3::Hasher::new();
        hash.update(&[u8::from(read.is_ok())]);
        hash.update(read.unwrap_or_default().as_bytes());
        Some(*hash.finalize().as_bytes())
    }

    fn bytes(out: &mut Vec<u8>, v: &[u8]) {
        out.extend((v.len() as u64).to_le_bytes());
        out.extend(v);
    }

    impl EffectiveSettings {
        /// Whether any translator switch is set: such a run keys its translations apart.
        pub fn custom(&self) -> bool {
            self.switches.iter().any(|(_, v)| v.is_some()) || !self.later.is_empty() || self.profile_file.is_some()
        }

        /// A versioned, length-prefixed encoding of every field: destructured so that a field
        /// added to the struct cannot be left out of the key.
        pub fn encode(&self) -> Vec<u8> {
            let Self {
                facts,
                float_bits,
                loop_limit,
                loop_report,
                shader_opt,
                plain_ints,
                classifier_uint,
                coherent_views,
                bvh_fences,
                heap_first_lane,
                root_budget_guard,
                no_live_quads,
                join_edges,
                kills,
                switches,
                later,
                profile_file,
            } = self;
            let TranslatorFacts {
                max_wave,
                amd,
                wine,
                rdna2,
                rx9000,
                nvidia,
                blackwell,
                native_16bit,
                view_heap,
                view_title,
            } = facts;
            let mut out = 1u32.to_le_bytes().to_vec();
            out.extend(max_wave.to_le_bytes());
            out.extend([amd, wine, rdna2, rx9000, nvidia, blackwell, native_16bit].map(|v| u8::from(*v)));
            for n in [view_heap, view_title, float_bits, loop_limit] {
                out.extend(n.to_le_bytes());
            }
            out.push(u8::from(*loop_report));
            out.extend(shader_opt.to_le_bytes());
            out.extend(
                [
                    plain_ints,
                    classifier_uint,
                    coherent_views,
                    bvh_fences,
                    heap_first_lane,
                    root_budget_guard,
                    no_live_quads,
                    join_edges,
                ]
                .map(|v| u8::from(*v)),
            );
            out.push(u8::from(kills.is_some()));
            if let Some(v) = kills {
                bytes(&mut out, v.as_bytes());
            }
            out.extend((switches.len() as u64).to_le_bytes());
            for (name, value) in switches {
                bytes(&mut out, name.as_bytes());
                out.push(u8::from(value.is_some()));
                if let Some(v) = value {
                    bytes(&mut out, v.as_encoded_bytes());
                }
            }
            out.extend((later.len() as u64).to_le_bytes());
            for (name, v) in later {
                bytes(&mut out, name.as_bytes());
                bytes(&mut out, v.as_encoded_bytes());
            }
            out.push(u8::from(profile_file.is_some()));
            if let Some(hash) = profile_file {
                out.extend(hash);
            }
            out
        }
    }

    /// The BLAKE3 of [`EffectiveSettings::encode`], domain-separated.
    pub fn settings_hash(s: &EffectiveSettings) -> [u8; 32] {
        let mut hash = blake3::Hasher::new();
        hash.update(b"larp translation settings\0");
        hash.update(&s.encode());
        *hash.finalize().as_bytes()
    }
}

#[cfg(test)]
mod key_tests {
    use super::key::*;

    #[test]
    fn forced_wave_and_lean_scopes_never_enter_the_snapshot() {
        let before = effective_settings();
        super::lower::with_forced_wave32(|| {
            assert!(super::host_uses_wave32());
            assert_eq!(effective_settings(), before);
            assert_eq!(super::with_promote_cbvs_disabled(effective_settings), before);
        });
        assert_eq!(effective_settings(), before);
    }

    #[test]
    fn every_fact_and_switch_moves_the_settings_hash() {
        let base = effective_settings();
        let h = settings_hash(&base);
        let facts = base.facts;
        let mut moved = vec![
            TranslatorFacts { max_wave: facts.max_wave ^ 96, ..facts },
            TranslatorFacts { amd: !facts.amd, ..facts },
            TranslatorFacts { wine: !facts.wine, ..facts },
            TranslatorFacts { rdna2: !facts.rdna2, ..facts },
            TranslatorFacts { rx9000: !facts.rx9000, ..facts },
            TranslatorFacts { nvidia: !facts.nvidia, ..facts },
            TranslatorFacts { blackwell: !facts.blackwell, ..facts },
            TranslatorFacts { native_16bit: !facts.native_16bit, ..facts },
            TranslatorFacts { view_heap: facts.view_heap + 1, ..facts },
            TranslatorFacts { view_title: facts.view_title + 1, ..facts },
        ]
        .into_iter()
        .map(|facts| EffectiveSettings { facts, ..base.clone() })
        .collect::<Vec<_>>();
        moved.push(EffectiveSettings { shader_opt: base.shader_opt ^ 1, ..base.clone() });
        moved.push(EffectiveSettings { join_edges: !base.join_edges, ..base.clone() });
        moved.push(EffectiveSettings { kills: Some("all".into()), ..base.clone() });
        moved.push(EffectiveSettings { profile_file: Some([1; 32]), ..base.clone() });
        let mut later = base.clone();
        later.later.push(("LARP_CUBE_ARRAYS", "0".into()));
        moved.push(later);
        let mut switched = base.clone();
        switched.switches[0].1 = Some(match &switched.switches[0].1 {
            Some(v) if v == "1" => "0".into(),
            _ => "1".into(),
        });
        moved.push(switched);
        let hashes: Vec<_> = moved.iter().map(settings_hash).collect();
        for (n, moved_hash) in hashes.iter().enumerate() {
            assert_ne!(*moved_hash, h, "{:?}", moved[n]);
            assert!(hashes[n + 1..].iter().all(|other| other != moved_hash), "{n}");
        }
        assert_eq!(settings_hash(&base.clone()), h);
    }

    #[test]
    fn a_set_switch_is_custom_and_cannot_alias_its_neighbour() {
        let mut s = effective_settings();
        s.switches.iter_mut().for_each(|(_, v)| *v = None);
        s.later.clear();
        s.profile_file = None;
        assert!(!s.custom());
        let mut a = s.clone();
        a.switches[0].1 = Some("1".into());
        assert!(a.custom());
        let mut b = s.clone();
        b.switches[1].1 = Some("1".into());
        assert_ne!(a.encode(), b.encode());
        // Length-prefixed: an empty value is not an unset one.
        let mut empty = s.clone();
        empty.switches[0].1 = Some("".into());
        assert_ne!(empty.encode(), s.encode());
        let mut later = s.clone();
        later.later.push(("LARP_WATER_TAPS", "1".into()));
        assert!(later.custom());
    }

    #[test]
    fn later_switches_are_disjoint_from_the_listed_ones() {
        for name in LATER_SWITCHES {
            assert!(!crate::SWITCHES.contains(name), "{name}");
        }
    }
}

/// The lowering and clean-up passes that run before DXIL is written.
/// `LARP_SHADER_OPT`:
/// - unset: every pass except fast floating-point math on AMD devices
///   outside the RX 9000 allowlist. `LARP_AMD_FAST_FP=0/1` overrides both
///   fast passes on AMD.
/// - `0`: disable all optional passes.
/// - a number (decimal or `0x` hex): those passes; 1 dead code, 2 constants
///   and identities, 4 one instruction for one value, 8 what a branch taken
///   says about its condition, 16 one read for one place within a block,
///   32 a first-lane read of two host waves without the round that asks
///   which half has a lane (where every lane has one).
///   64 one read for one place of a buffer the program cannot change,
///   over the blocks above it.
///   128 unsigned address bounds and integer cast chains.
///   256 host float multiplication for legacy instructions, including its
///   usual signed-zero and NaN/Inf behavior.
///   512 fast-math flags on f32 binary ops (`fast`), hardware `legacyF32ToF16`,
///   direct `FMax`/`FMin`/`Frac`/`FMad`/`Saturate`, and f32 algebraic folding.
///   1024 native float classification and folds for lane counts, uniform
///   broadcasts, quad differences, float joins, and (with 512) f16 round trips.
///   2048 eliminate per-lane register selects where all uses share a guard,
///   and reuse dominating values exposed by late rewrites.
///   4096 coalescing contiguous raw SRV loads (`WIDE`) and Wave32 cooperative
///   interval scan loop rewriting.
///   8192 raw SRV load reuse across write-free dominated blocks (`DOM_LOADS`).
///
/// Part of the translation: the shader cache keys on it (`larp-gpu`'s
/// does).
pub fn shader_opt() -> u32 {
    // A tool may ask before a device is selected. Cache the parsed options,
    // then choose the effective mask for both translation and the cache key.
    static PASSES: std::sync::OnceLock<ShaderPasses> = std::sync::OnceLock::new();
    let passes = PASSES.get_or_init(|| {
        let mask = std::env::var("LARP_SHADER_OPT").ok();
        let fast = std::env::var("LARP_AMD_FAST_FP").ok();
        ShaderPasses::new(mask.as_deref(), fast.as_deref())
    });
    if !host_is_amd() {
        passes.other
    } else if RX_9000.load(std::sync::atomic::Ordering::Relaxed) {
        passes.rx_9000
    } else {
        passes.radeon
    }
}

struct ShaderPasses {
    other: u32,
    radeon: u32,
    rx_9000: u32,
}

impl ShaderPasses {
    fn new(mask: Option<&str>, fast: Option<&str>) -> Self {
        let other = shader_passes(mask, fast, false);
        let radeon = shader_passes(mask, fast, true);
        // Both masks already honor an explicit LARP_SHADER_OPT. Only a
        // recognized AMD override should replace the family default.
        let rx_9000 = if lighting_override(fast).is_some() { radeon } else { other };
        Self { other, radeon, rx_9000 }
    }
}

fn lighting_override(value: Option<&str>) -> Option<bool> {
    match value?.trim() {
        s if s == "1" || s.eq_ignore_ascii_case("on") || s.eq_ignore_ascii_case("true") => Some(true),
        s if s == "0" || s.eq_ignore_ascii_case("off") || s.eq_ignore_ascii_case("false") => Some(false),
        _ => None,
    }
}

/// Adapted from VGLALALA/vodka-rdna 91aa79c. Fast math can spread NaN/Inf
/// through indirect lighting on Radeon. A valid explicit mask still wins.
fn shader_passes(value: Option<&str>, amd_fast: Option<&str>, amd: bool) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    let all = bitcode::opt::ALL | FAST_MUL_LEGACY | FAST_FP | CLASS_CONE_MUL;
    let default = if amd && lighting_override(amd_fast) != Some(true) {
        all & !(FAST_FP | FAST_MUL_LEGACY | CLASS_CONE_MUL)
    } else {
        all
    };
    parsed.map_or(default, |n| n & all)
}

#[cfg(test)]
#[test]
fn fast_legacy_mul_is_on_by_default_and_can_be_disabled() {
    let parse_shader_opt = |value| shader_passes(value, None, false);
    assert_ne!(parse_shader_opt(None) & FAST_MUL_LEGACY, 0);
    assert_ne!(parse_shader_opt(Some("invalid")) & FAST_MUL_LEGACY, 0);
    assert_eq!(parse_shader_opt(Some("0x100")), FAST_MUL_LEGACY);
    assert_eq!(parse_shader_opt(Some("256")), FAST_MUL_LEGACY);
    assert_eq!(parse_shader_opt(Some("0")), 0);
    assert_eq!(parse_shader_opt(Some("255")) & FAST_MUL_LEGACY, 0);
}

#[cfg(test)]
#[test]
fn fast_fp_is_on_by_default_and_can_be_disabled() {
    let parse_shader_opt = |value| shader_passes(value, None, false);
    assert_ne!(parse_shader_opt(None) & FAST_FP, 0);
    assert_ne!(parse_shader_opt(Some("invalid")) & FAST_FP, 0);
    assert_eq!(parse_shader_opt(Some("0x200")), FAST_FP);
    assert_eq!(parse_shader_opt(Some("512")), FAST_FP);
    assert_eq!(parse_shader_opt(Some("0")), 0);
    assert_eq!(parse_shader_opt(Some("511")) & FAST_FP, 0);
}

#[test]
fn amd_lighting_masks_only_fast_math_unless_explicitly_requested() {
    let all = shader_passes(None, None, false);
    let strict = all & !(FAST_FP | FAST_MUL_LEGACY | CLASS_CONE_MUL);
    assert_ne!(strict, all);
    for mask in [None, Some(""), Some("bogus")] {
        for fast in [None, Some("0"), Some(" OFF "), Some("false"), Some("typo")] {
            assert_eq!(shader_passes(mask, fast, true), strict);
            assert_eq!(shader_passes(mask, fast, false), all);
        }
        for fast in ["1", " on ", "TRUE"] {
            assert_eq!(shader_passes(mask, Some(fast), true), all);
        }
    }
    assert_eq!(shader_passes(Some("0"), Some("1"), true), 0);
    assert_eq!(shader_passes(Some("0x300"), None, true), FAST_FP | FAST_MUL_LEGACY);
    assert_eq!(shader_passes(Some("512"), Some("0"), true), FAST_FP);
}

#[test]
fn rx_9000_passes_preserve_the_release_mask_and_honor_explicit_settings() {
    for id in [0x7550, 0x7590] {
        assert!(rx_9000_device(0x1002, id));
        assert!(!rx_9000_device(0x10de, id));
    }
    for id in [0, 0x73df, 0x73f0, 0x744c, 0x7480, 0x754f, 0x7551, 0x758f, 0x7591, 0x75a0] {
        assert!(!rx_9000_device(0x1002, id));
    }
    let all = shader_passes(None, None, false);
    let strict = all & !(FAST_FP | FAST_MUL_LEGACY | CLASS_CONE_MUL);
    for mask in [None, Some(""), Some("bad")] {
        for fast in [None, Some(""), Some("invalid"), Some("1"), Some(" ON ")] {
            assert_eq!(ShaderPasses::new(mask, fast).rx_9000, all);
        }
        for fast in ["0", "false", " OFF "] {
            let passes = ShaderPasses::new(mask, Some(fast));
            assert_eq!((passes.other, passes.radeon, passes.rx_9000), (all, strict, strict));
        }
    }
    for fast in [None, Some("1"), Some("0")] {
        let passes = ShaderPasses::new(Some("0x100"), fast);
        assert_eq!((passes.other, passes.radeon, passes.rx_9000), (256, 256, 256));
    }
}

/// `LARP_SHADER_LOOP_LIMIT`'s value; the default when it is unset,
/// unreadable or 0.
fn parse_loop_limit(value: Option<&str>) -> u32 {
    let parsed = value
        .map(str::trim)
        .and_then(|v| match v.strip_prefix("0x") {
            Some(hex) => u32::from_str_radix(hex, 16).ok(),
            None => v.parse().ok(),
        });
    match parsed {
        Some(n) if n > 0 => n,
        _ => lower::LOOP_LIMIT,
    }
}

/// The digest D3D12 checks in a DXBC container's header (bytes 4..20): the
/// hash of the container's bytes from 20 on, as translations carry it
/// (`container::hash`). For containers made elsewhere (shader replacement).
pub fn container_digest(container: &[u8]) -> [u8; 16] {
    container::hash(container.get(20..).unwrap_or_default())
}

/// A translated shader and what the host binds for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostShader {
    pub stage: HwStage,
    /// The DXIL container, hashed as D3D12 expects.
    pub dxil: Vec<u8>,
    /// The user-data dwords the shader reads.
    pub user_data: Vec<UserData>,
    /// Immediate samplers: the four sampler words of `s<n>`.
    pub samplers: Vec<[u32; 4]>,
    /// The same samplers decoded, `s<n>` at position n: the static sampler
    /// descriptions the host's root signature declares.
    pub static_samplers: Vec<StaticSampler>,
    /// Root CBVs the shader reads: root parameter indices, each bound as
    /// `b<index>` in [`ROOT_CBV_SPACE`].
    pub root_cbvs: Vec<u8>,
    /// Root SRVs (raw buffers) the shader reads: `t<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_srvs: Vec<u8>,
    /// Root UAVs (raw buffers) the shader reads or writes: `u<index>` in
    /// [`ROOT_CBV_SPACE`].
    pub root_uavs: Vec<u8>,
    /// Heap descriptors that can be selected from root state at bind time.
    pub root_indexed_views: Vec<crate::resource::RootIndexedView>,
    /// Table descriptors (root parameter, dword in the table), in order,
    /// whose buffer the shader moves sixteen bits a channel through as
    /// unsigned integers, through an unsigned handle: every access through
    /// the place is a d16
    /// typed access (`buffer_load_format_d16_*`, `buffer_store_format_d16_*`)
    /// or a format load whose result the code reads only as halves, and the
    /// program picks nothing from that table at run time. On the console
    /// those 16 bits move as they are through a 16-bit integer view (the
    /// title's `R16G16B16A16_UINT` and `R16_UINT` buffers) and a 16-bit
    /// float one alike; an unsigned view carries them unchanged, and the
    /// host shows a 16-bit float or signed buffer view at these places as
    /// the unsigned format of the same layout.
    pub half_views: Vec<(u8, u32)>,
    /// The accesses lowered so, for the log.
    pub half_accesses: u32,
    /// A console wave64 compute program run as two host waves of 32 that meet at a group
    /// barrier around its LDS accesses (`lower::Lower::split_lds`): the meetings made, and
    /// those left out where no LDS write can lie since the halves last met
    /// (`lower::lds_left_out`). Zero for every other program.
    pub lds_meetings: [u32; 2],
    /// The tables' constant views the program reads, each one it loads from
    /// a fixed place in a table ([`SLOT_TABLES`]): root parameter, dword of
    /// the view in its table, the end of the bytes it reads there at
    /// offsets fixed in its code, and the number of its reads at offsets
    /// the code computes. For the host's diagnostics: the reads past a
    /// view's size.
    pub constant_reads: Vec<(u8, u32, u32, u32)>,
    /// The table entries (root parameter, entry) whose dword the program
    /// takes as a view's heap slot alone: it reads the view's descriptor as
    /// numbers (its size), reads or writes the view through a handle that
    /// is no raw shader view's, or (for the programs
    /// `by_hash::BOUNDED_SCALAR_READS` names) needs its bounds for a scalar
    /// buffer read at an offset the code computes. With
    /// [`EVERY_ENTRY`] for the entry: any entry of the table (it reaches
    /// the table for such a use at a place its code does not fix). At
    /// every other entry the host may name a buffer view's bytes where they
    /// lie in place of a view ([`BYTES_IN_HEAP`]): the program makes only
    /// raw handles of it, which take the dword either way, or none.
    pub slot_views: Vec<(u8, u32)>,
    /// Static table-bound constant buffers promoted to native root CBVs
    /// (`b<b_reg>` in [`ROOT_CBV_SPACE`]): `(b_reg, table_root_slot, table_entry_index)`.
    pub promoted_cbvs: Vec<(u8, u8, u32)>,
    /// Static read-only constant-offset table buffer SRVs promoted to native root
    /// SRVs (`t<t_reg>` in [`ROOT_CBV_SPACE`]):
    /// `(t_reg, table_root_slot, table_entry_index, max_bytes)`.
    pub promoted_srvs: Vec<(u8, u8, u32, u32)>,
    /// Static read-only table SRVs (dynamic-offset raw buffers and textures/typed buffers)
    /// promoted to 1-DWORD native root descriptor tables (`t<t_reg>` in
    /// [`PROMOTED_TABLE_SRV_SPACE`]):
    /// `(t_reg, table_root_slot, table_entry_index, dxil_shape)` where `dxil_shape` is
    /// `1,2,4,5,6,7,10,11` with bit `0x80` set for unsigned-integer typed views.
    pub promoted_table_srvs: Vec<(u8, u8, u32, u8)>,
    /// How many of [`Self::promoted_table_srvs`], counted from its end, share
    /// one root descriptor table (a *bundle*, `LARP_BUNDLE_TABLE_SRVS`).
    pub promoted_bundle: u8,
    /// Sampler tables bound as root descriptor tables (`s<s_reg>..` in
    /// [`PROMOTED_TABLE_SRV_SPACE`], `LARP_PROMOTE_SAMPLERS`):
    /// `(first_s_reg, table_root_slot, first_entry, count)`.
    pub promoted_samplers: Vec<(u8, u8, u32, u8)>,
    /// Static table UAVs promoted to a 1-DWORD root descriptor table
    /// (`u<u_reg>` in [`PROMOTED_TABLE_SRV_SPACE`], `LARP_PROMOTE_TABLE_UAVS`):
    /// `(u_reg, table_root_slot, table_entry_index, dxil_shape)`.
    pub promoted_table_uavs: Vec<(u8, u8, u32, u8)>,
    /// Number of planned raw table SRVs (`t0..t(base-1)`) ahead of any promoted
    /// raw table UAVs in `USER_PROMOTED_SRV_SHIFTS`.
    pub raw_uav_shift_base: u8,
    /// True when non-heap [`SLOT_TABLES`] words pack `(shift >> 2)` in bits
    /// `28..29` (`SHIFT_PACK_SHIFT`).
    pub packed_shifts: bool,
}

/// The entry of [`HostShader::slot_views`] that stands for every entry of
/// its table.
pub const EVERY_ENTRY: u32 = u32::MAX;

/// The most DWORDs a D3D12 root signature holds.
pub const ROOT_SIGNATURE_DWORDS: u32 = 64;

/// The most root-signature DWORDs one stage's parameters may take while it
/// carries promoted bindings (`LARP_ROOT_BUDGET_GUARD`).
pub fn stage_root_cap(stage: HwStage) -> u32 {
    match stage {
        HwStage::Cs => ROOT_SIGNATURE_DWORDS,
        HwStage::Ps => 36,
        _ => 28,
    }
}

/// The root-signature DWORDs of one stage's parameters as `larp-gpu`
/// declares them (`pipeline/host.rs`).
pub fn root_dwords_of(user_dwords: u32, root_cbvs: &[u8], root_srvs: &[u8], root_uavs: &[u8], tables: u32) -> u32 {
    let srvs: u32 = root_srvs.iter().map(|&s| if s == SLOT_TABLES { 1 } else { 2 }).sum();
    let uavs: u32 = root_uavs.iter().map(|&s| if s < 64 { 1 } else { 2 }).sum();
    user_dwords + 2 * root_cbvs.len() as u32 + srvs + uavs + tables
}

impl HostShader {
    /// Size of the user-data buffer the shader declares, in dwords (a
    /// multiple of 4; 0 when it reads none). Root constants must cover it.
    pub fn user_data_dwords(&self) -> u32 {
        let n = self
            .user_data
            .iter()
            .map(|u| u.index + 1)
            .max()
            .unwrap_or(0);
        n.next_multiple_of(4)
    }

    /// The root-signature DWORDs this stage's parameters take ([`root_dwords_of`]).
    pub fn root_dwords(&self) -> u32 {
        root_dwords_of(
            self.user_data_dwords(),
            &self.root_cbvs,
            &self.root_srvs,
            &self.root_uavs,
            promoted_tables_of(
                self.promoted_table_srvs.len(),
                self.promoted_bundle,
                self.promoted_samplers.len(),
                self.promoted_table_uavs.len(),
            ),
        )
    }

    /// The entries of [`Self::promoted_table_srvs`] that have a root
    /// descriptor table each, and those of the bundle ([`Self::promoted_bundle`]).
    pub fn table_srv_split(&self) -> (&[(u8, u8, u32, u8)], &[(u8, u8, u32, u8)]) {
        let n = self.promoted_table_srvs.len();
        let bundled = bundle_len(n, self.promoted_bundle);
        self.promoted_table_srvs.split_at(n - bundled)
    }

    /// The bundle's range: its first register and its descriptor count.
    pub fn bundle_range(&self) -> Option<(u8, u8)> {
        let (_, bundled) = self.table_srv_split();
        let (first, last) = (bundled.first()?.0, bundled.last()?.0);
        Some((first, last.checked_sub(first)?.checked_add(1)?))
    }

    /// Whether any binding of the stage was promoted out of its tables.
    pub fn has_promotions(&self) -> bool {
        !(self.promoted_cbvs.is_empty()
            && self.promoted_srvs.is_empty()
            && self.promoted_table_srvs.is_empty()
            && self.promoted_samplers.is_empty()
            && self.promoted_table_uavs.is_empty())
    }
}

/// How many of `n` promoted table SRVs a bundle of `bundle` holds.
pub fn bundle_len(n: usize, bundle: u8) -> usize {
    let b = usize::from(bundle).min(n);
    if b >= 2 { b } else { 0 }
}

/// The root descriptor tables the promoted bindings take, a DWORD each.
pub fn promoted_tables_of(table_srvs: usize, bundle: u8, samplers: usize, table_uavs: usize) -> u32 {
    let bundled = bundle_len(table_srvs, bundle);
    (table_srvs - bundled + usize::from(bundled != 0) + samplers + usize::from(table_uavs != 0)) as u32
}

/// One dword of user data and the root parameter that fills it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UserData {
    /// Dword in the user-data buffer (the console's user-data index).
    pub index: u32,
    /// Root parameter index in the title's root signature.
    pub slot: u8,
    /// `Constants` or `Table` (see the module notes for the value).
    pub root: RootType,
    /// Dword within the parameter.
    pub dword: u32,
}

/// Translates `container` as its raw reflection sibling (Beer, for DLSS Ray Reconstruction): the
/// programs in [`RR_RAW`] hand the denoiser the raw reflection signal instead of the title's own
/// filtered one. Any other program translates exactly as [`translate`] does. Adapted from
/// larp-more-better v0.8.1 (Beer, GPL-3.0-or-later).
pub fn translate_rr_raw(container: &[u8], raw: RrRaw) -> Result<HostShader, ShaderError> {
    by_hash::with_rr_raw(raw, || translate(container))
}

/// The [`rules_for`] key of `container`'s raw reflection sibling (see [`translate_rr_raw`]).
pub fn rules_for_rr_raw(container: &[u8], raw: RrRaw) -> [u8; 32] {
    by_hash::with_rr_raw(raw, || rules_for(container))
}

/// Translates the vertex, pixel, compute or mesh program of a console
/// shader container.
pub fn translate(container: &[u8]) -> Result<HostShader, ShaderError> {
    let first = translate_for_host(container);
    // A host whose widest waves are 64 lanes (AMD RDNA) runs waves of 32 too: a program that
    // does not translate for 64 lanes is translated once more with the forms for 32 lanes,
    // the ones tested on NVIDIA. Every program that translates stays as it was.
    if matches!(first, Err(ShaderError::Unsupported { .. })) && host_is_amd() && lower::host_runs_wave64() && !host_uses_wave32() {
        if let Ok(shader) = lower::with_forced_wave32(|| translate_for_host(container)) {
            return Ok(shader);
        }
    }
    first
}

/// [`translate`] with the forms of the host's wave size (or those [`lower::with_forced_wave32`]
/// asks for).
fn translate_for_host(container: &[u8]) -> Result<HostShader, ShaderError> {
    let _zone = larp_tracy::zone!("shader: translate");
    let c = Container::parse(container)?;
    let mut native = translated_program(&c)?;
    // The PostFX effects [`with_postfx_strips`] leaves out, in the console code before anything
    // reads it: every form and retry below starts from this program (as Darner's
    // `translate_plain`).
    postfx::apply(&mut native);
    tile_balance::apply(container, &mut native);
    let p = crate::spill::build(&native)?;
    // Host ray queries in place of listed structure walks ([`sites`]); as before if that
    // form does not translate.
    if let Some(q) = sites::substituted(&c, &native, &p) {
        match translate_built(&c, &native, &q) {
            Ok(shader) => return Ok(shader),
            Err(e) => sites::note(by_hash::hash(&c), &format!("translated with its walks: {e}")),
        }
    }
    translate_built(&c, &native, &p)
}

/// A pixel variant paired only with a reduced mesh output signature.
/// Preserve the normal and quad variants' original interpolation and ABI.
pub fn link_pixel(original: &[u8], quad: bool, lean: bool) -> Result<HostShader, ShaderError> {
    lower::with_linked_pixel(|| {
        let emit = || if quad { translate_quad_masked(original) } else { translate(original) };
        if lean { with_promote_cbvs_disabled(emit) } else { emit() }
    })
}

/// The translation of a mesh or pixel program whose 16-bit values go from one to the other two to a dword, as they do on the console: the host
/// keeps room for every column a mesh program hands on, and with fewer it holds more of its groups at a time. A pair needs both so.
/// `None`: no value between the two stages has 16 bits.
pub fn translate_packed(original: &[u8], quad: bool, lean: bool) -> Result<Option<HostShader>, ShaderError> {
    let c = Container::parse(original)?;
    let halves = |name: FourCC| -> Result<bool, ShaderError> {
        Ok(match c.part(name) {
            Some(part) => signature(part.data)?.iter().any(|e| e.half && e.kind == 0 && e.comp == 9),
            None => false,
        })
    };
    if !(halves(FourCC::ISG1)? || halves(FourCC::OSG1)?) {
        return Ok(None);
    }
    lower::with_packed_halves(|| {
        let emit = || if quad { translate_quad_masked(original) } else { translate(original) };
        if lean { with_promote_cbvs_disabled(emit) } else { emit() }
    })
    .map(Some)
}

/// Oversized mesh stages cache a depth-only form. A color pipeline must
/// link these against its actual pixel signature before PSO creation. Keep
/// the same root ABI and never infer reachability from a shader hash.
pub fn link_mesh(
    original: &[u8], cached: &[u8], pixel: &[u8], lean: bool,
) -> Result<Option<HostShader>, ShaderError> {
    let element_count = |bytes: &[u8]| -> Result<u32, ShaderError> {
        let c = Container::parse(bytes)?;
        c.part(FourCC::OSG1).map_or(Ok(0), |part| crate::dxbc::u32_at(part.data, 0))
    };
    if element_count(original)? <= element_count(cached)? {
        return Ok(None);
    }
    let ps = Container::parse(pixel)?;
    let mut inputs = Vec::new();
    if let Some(part) = ps.part(FourCC::ISG1) {
        inputs = signature(part.data)?;
        let base = crate::dxbc::u32_at(part.data, 4)? as usize;
        for (i, input) in inputs.iter_mut().enumerate() {
            input.usage = part.data.get(base + 32 * i + 25)
                .ok_or(ShaderError::Malformed("missing pixel usage"))? >> input.col;
        }
    }
    lower::with_mesh_inputs(inputs, || {
        let emit = || translate(original);
        if lean { with_promote_cbvs_disabled(emit) } else { emit() }
    }).map(Some)
}

/// [`translate`] of a pixel program's container, as the variant that takes the
/// quad sample mask: the program begins by killing every pixel whose bit of the
/// [`USER_QUAD_MASK`] dword is clear, and is depth-tested after it runs
/// (`lower::with_quad_mask`). Programs of other stages translate as by [`translate`].
pub fn translate_quad_masked(container: &[u8]) -> Result<HostShader, ShaderError> {
    lower::with_quad_mask(|| translate(container))
}

/// The pixel stage of the quad mask variant of a pipeline that has none (depth or
/// stencil only): it reads the position the first stage writes (`first`, its
/// translation's container, at the same row of its signature), kills the pixels
/// whose bit of the [`USER_QUAD_MASK`] dword is clear and writes no target.
pub fn quad_mask_ps(first: &[u8]) -> Result<HostShader, ShaderError> {
    let c = Container::parse(first)?;
    let outputs = match c.part(FourCC::OSG1) {
        Some(part) => signature(part.data)?,
        None => Vec::new(),
    };
    let mut position = outputs
        .into_iter()
        .find(|e| e.kind == 3)
        .ok_or(ShaderError::Malformed("a first stage that writes no position"))?;
    position.interp = 4;
    position.usage = 0;
    let mut s = shader::Shader::new(true);
    s.inputs = vec![position];
    let b = s.entry;
    let h = s.user_data_handle();
    // The row plus the host's zero, as every user-data read ([`USER_ZERO`]). Adapted from
    // VODKA v0.9.0 (1b022a53a, #3920), GPL-3.0-or-later.
    let zeroed = lower::user_zero_wanted(HwStage::Ps) && lower::promoted_row_zero();
    s.user_data = 1 + u32::from(zeroed);
    let row = s.m.i32(0);
    let mut r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
    if zeroed {
        let zero = s.m.extract(b, r, 1);
        let row = s.m.bin(b, bitcode::Bin::Add, row, zero);
        r = s.op(b, "cbufferLoadLegacy.i32", bitcode::Attr::ReadOnly, s.t.cbuf_ret, 59, &[h, row]);
    }
    let mask = s.m.extract(b, r, 0);
    s.kill_by_quad_mask(b, 0, mask);
    s.m.terminate(b, bitcode::Term::Ret);
    let mut user_data = vec![UserData { index: 0, slot: 0, root: RootType::Other(USER_QUAD_MASK), dword: 0 }];
    if zeroed {
        user_data.push(UserData { index: 1, slot: 0, root: RootType::Other(USER_ZERO), dword: 0 });
    }
    Ok(HostShader {
        stage: HwStage::Ps,
        dxil: s.finish(),
        user_data,
        samplers: Vec::new(),
        static_samplers: Vec::new(),
        root_cbvs: Vec::new(),
        root_srvs: Vec::new(),
        root_uavs: Vec::new(),
        root_indexed_views: Vec::new(),
        half_views: Vec::new(),
        half_accesses: 0,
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
        lds_meetings: [0; 2],
    })
}

/// The program of `c` that [`translate`] translates: its vertex, pixel, compute or mesh
/// program.
fn translated_program(c: &Container) -> Result<NativeProgram, ShaderError> {
    let dxil = c
        .part(FourCC::DXIL)
        .ok_or(ShaderError::Malformed("no DXIL part"))?;
    crate::native_programs(dxil.data)?
        .into_iter()
        .find(|p| {
            matches!(
                p.stage,
                HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms
            )
        })
        .ok_or(ShaderError::Unsupported {
            offset: 0,
            what: "a container without a vertex, pixel, compute or mesh program",
        })
}

/// Whether [`translate`] of `container` can differ between builds with and without the
/// `diagnostics` feature: in a diagnostics build, for a program with a site with a candidate body
/// in [`sites`]' table, which such a build counts ([`sites::counted`], for no other program).
/// The translation reads the feature nowhere else but in [`loop_limit`], whose value is a setting
/// of its own. The shader cache keys on it.
pub fn differs_by_diagnostics(container: &[u8]) -> bool {
    sites::counted() && Container::parse(container).is_ok_and(|c| sites::has_bodies(by_hash::hash(&c)))
}

/// [`translate`] of the program built. A pixel program whose killed lanes go on with their
/// quad ([`structure::live_quad_sources`]) and does not translate so is translated with them
/// leaving at the kill ([`structure::without_live_quads`]), as before they went on. With
/// [`no_live_quads`] on, the first form is not tried: such a program is translated with every
/// lane going on past the kill if `LARP_KILLS_GO_ON` takes it ([`kills_go_on`]: an AMD
/// card's default but on RDNA 2, unless turned off), else with the killed lanes leaving at the
/// kill.
fn translate_built(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    FELL_BACK.with(|f| f.set(None));
    if native.stage != HwStage::Ps {
        // Whole-quad mode is a pixel program's: no other stage has a kill that goes on.
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    if no_live_quads() {
        if kills_go_on_takes(kills_go_on(), lower::host_is_amd(), kills_go_on_default(), by_hash::hash(c))
            && !structure::live_quad_sources(p).is_empty()
        {
            // Every lane goes on past the kills; a program that does not translate so leaves
            // at them, as one that does not translate in the first form does.
            return match lower::with_kills_going_on(|| translate_structured(c, native, p)) {
                Err(e) => {
                    FELL_BACK.with(|f| f.set(Some(e)));
                    structure::without_live_quads(|| translate_structured(c, native, p))
                }
                r => r,
            };
        }
        return structure::without_live_quads(|| translate_structured(c, native, p));
    }
    match translate_structured(c, native, p) {
        Err(e) if !structure::live_quad_sources(p).is_empty() => {
            FELL_BACK.with(|f| f.set(Some(e)));
            structure::without_live_quads(|| translate_structured(c, native, p))
        }
        r => r,
    }
}

/// Whether killed pixels leave at the kill rather than go on with their quad: on AMD hosts,
/// where the other form lost the device seconds into the world (larp #353, #430; why AMD's
/// driver faults on it is not known). `LARP_NO_LIVE_QUADS`: `1` on, `0` off.
pub fn no_live_quads() -> bool {
    match std::env::var("LARP_NO_LIVE_QUADS").ok().as_deref().map(str::trim) {
        Some("1") => true,
        Some("0") => false,
        _ => lower::host_is_amd(),
    }
}

/// [from larp #3535] `LARP_KILLS_GO_ON`: of the pixel programs [`no_live_quads`] takes, those
/// translated with every lane going on past the kill, the killed ones until the export
/// ([`lower::with_kills_going_on`]), instead of with the killed lanes leaving at the kill.
/// `0`, `all`, `rdna-exclusions` or a list of program hashes ([`read_kills_go_on`]). Unset, it takes every such
/// program on an AMD card but an RX 6000 one ([`kills_go_on_default`]); on another card it
/// takes none, whatever it says ([`kills_go_on_takes`]). `0` gives the translations from
/// before this form: the switch to set where the form removes the device.
///
/// With the killed lanes leaving at the kill, the lanes beside them lose their quad partners:
/// the level of detail of a texture sampled past the kill is undefined there, which shows as
/// thin stair-stepped outlines above tree canopies (larp #3027). In this form a lane that goes
/// on keeps its partners, and as in the other form no lane reads the live bits of its quad
/// (`isHelperLane`, quad reads) and none leaves at the kill: the two things the first form
/// does where AMD's Windows driver removed the device (larp #353).
#[derive(Debug, Clone, PartialEq, Eq)]
enum KillsGoOn {
    /// Not set, or not readable: every such program where [`kills_go_on_default`] holds.
    ByHost,
    /// Keep the host policy except on five reported AMD driver hangs.
    RdnaExclusions,
    /// `0`, `off`, `none`, `false`, `no`.
    None,
    /// `1`, `on`, `all`, `true`, `yes`, also as one entry of a list (`all,<hash>`).
    All,
    /// A list of program hashes (16 hex digits each, `0x` before them allowed, by commas), in order.
    Named(Vec<u64>),
}

/// The words for every program and for none, as `LARP_KILLS_GO_ON` takes them (case aside).
const KILLS_GO_ON_ALL: [&str; 5] = ["1", "on", "all", "true", "yes"];
const KILLS_GO_ON_NONE: [&str; 5] = ["0", "off", "none", "false", "no"];

// VGLALALA, vodka-rdna #63 (v1.3.3, retained in v1.4.0). Keep this
// diagnostic opt-in until the driver and foliage comparisons are complete.
const RDNA_DISCARD_PROGRAMS: [u64; 5] = [
    0x35df_f737_5942_8365,
    0x43fc_2af1_f709_20f1,
    0x59b1_ba49_4f18_c894,
    0xb375_6505_5f2f_7d3b,
    0xc10e_7d95_d826_6d2a,
];

/// [`KillsGoOn`] of a `LARP_KILLS_GO_ON` value, and the entries of a list that are no program
/// hash and no word for every program, as written (for the log, [`kills_go_on_unread`]).
fn read_kills_go_on(value: Option<&str>) -> (KillsGoOn, Vec<String>) {
    let v = value.map(str::trim).unwrap_or_default();
    let word = v.to_ascii_lowercase();
    if word.is_empty() {
        return (KillsGoOn::ByHost, Vec::new());
    }
    if word == "rdna-exclusions" {
        return (KillsGoOn::RdnaExclusions, Vec::new());
    }
    if KILLS_GO_ON_NONE.contains(&word.as_str()) {
        return (KillsGoOn::None, Vec::new());
    }
    if KILLS_GO_ON_ALL.contains(&word.as_str()) {
        return (KillsGoOn::All, Vec::new());
    }
    let hash = |h: &str| {
        let digits = h.strip_prefix("0x").or_else(|| h.strip_prefix("0X")).unwrap_or(h);
        (digits.len() == 16).then(|| u64::from_str_radix(digits, 16).ok()).flatten()
    };
    let (mut named, mut unread, mut all) = (Vec::new(), Vec::new(), false);
    for entry in v.split(',').map(str::trim).filter(|h| !h.is_empty()) {
        if KILLS_GO_ON_ALL.contains(&entry.to_ascii_lowercase().as_str()) {
            all = true;
        } else if let Some(h) = hash(entry) {
            named.push(h);
        } else {
            unread.push(entry.to_owned());
        }
    }
    let asked = if all {
        // Every program: the hashes beside it name some of them.
        KillsGoOn::All
    } else if named.is_empty() || !unread.is_empty() {
        // An entry that is no hash: as not set, so the host keeps its default.
        KillsGoOn::ByHost
    } else {
        named.sort_unstable();
        named.dedup();
        KillsGoOn::Named(named)
    };
    (asked, unread)
}

impl KillsGoOn {
    /// Whether the pixel program `hash` has every lane go on past its kills, where `default`
    /// is what unset says ([`kills_go_on_default`]).
    fn takes(&self, default: bool, hash: u64) -> bool {
        match self {
            KillsGoOn::ByHost => default,
            KillsGoOn::RdnaExclusions => default && !RDNA_DISCARD_PROGRAMS.contains(&hash),
            KillsGoOn::None => false,
            KillsGoOn::All => true,
            KillsGoOn::Named(named) => named.binary_search(&hash).is_ok(),
        }
    }

    /// What the translation cache keys: nothing when no program is taken.
    fn key(&self, default: bool) -> Option<String> {
        match self {
            KillsGoOn::ByHost => default.then(|| "all".to_owned()),
            KillsGoOn::RdnaExclusions => default.then(|| "rdna-exclusions".to_owned()),
            KillsGoOn::None => None,
            KillsGoOn::All => Some("all".to_owned()),
            KillsGoOn::Named(named) => {
                Some(named.iter().map(|h| format!("{h:016x}")).collect::<Vec<_>>().join(","))
            }
        }
    }
}

fn kills_go_on_read() -> &'static (KillsGoOn, Vec<String>) {
    static ASKED: std::sync::OnceLock<(KillsGoOn, Vec<String>)> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| read_kills_go_on(std::env::var("LARP_KILLS_GO_ON").ok().as_deref()))
}

fn kills_go_on() -> &'static KillsGoOn {
    &kills_go_on_read().0
}

/// Whether `asked` (`LARP_KILLS_GO_ON`) takes the pixel program `hash`: only on an AMD card
/// (`host`), where unset it says `default` ([`kills_go_on_default`]). The form stands in for
/// the first one, which that host cannot run; another host runs the first form and keeps it,
/// whatever the switch says.
fn kills_go_on_takes(asked: &KillsGoOn, host: bool, default: bool, hash: u64) -> bool {
    host && asked.takes(default, hash)
}

/// Whether `LARP_KILLS_GO_ON` unset takes programs on this host ([`kills_go_on_default_for`]).
/// The host's vendor and family are read at each call (`set_host_amd`, `set_host_rdna2`, when
/// the host device is made), not kept.
fn kills_go_on_default() -> bool {
    kills_go_on_default_for(lower::host_is_amd(), lower::host_is_rdna2())
}

/// [`kills_go_on_default`] of a host by its vendor and whether it is an RX 6000 card: on for
/// AMD cards but those. The AMD build that shipped the form (SousaTrashBin's
/// v1.2.4-amd-full-3) left it off on RDNA 2, where it is not confirmed; there
/// `LARP_KILLS_GO_ON=all` asks for it.
fn kills_go_on_default_for(is_amd: bool, rdna2: bool) -> bool {
    is_amd && !rdna2
}

/// Whether the PCI device id `device` of an AMD (`0x1002`) adapter is an RDNA 2 card (RX 6000,
/// discrete), by the ranges Linux's `amdgpu` lists for its chips: Navi 21 (`0x73A0`-`0x73BF`),
/// Navi 22 (`0x73C0`-`0x73DF`), Navi 23 (`0x73E0`-`0x73FF`) and Navi 24 (`0x7420`-`0x743F`).
/// The RX 7600M XT (`0x73F0`, Navi 33) is an RDNA 3 exception inside the Navi 23 range.
/// The RDNA 2 graphics of APUs (Van Gogh, Rembrandt, Raphael, Mendocino) are not counted.
pub fn rdna2_device(device: u32) -> bool {
    device != 0x73F0 && matches!(device, 0x73A0..=0x73FF | 0x7420..=0x743F)
}

/// The entries of `LARP_KILLS_GO_ON` that were not read (no program hash, no word for every
/// program), as written: for the log, which this crate does not write.
pub fn kills_go_on_unread() -> &'static [String] {
    &kills_go_on_read().1
}

/// `LARP_KILLS_GO_ON` as it comes out on this host, for the translation cache's key and the
/// log: `all` (an AMD card's default included), a list of hashes, or nothing where it changes
/// no translation ([`kills_go_on_key_of`]), so the keys of the hosts and runs it changes
/// nothing for stay as they were.
pub fn kills_go_on_key() -> Option<String> {
    kills_go_on_key_of(no_live_quads(), kills_go_on(), lower::host_is_amd(), kills_go_on_default())
}

/// [`kills_go_on_key`] of the switches as read (`no_live`: [`no_live_quads`], `asked`:
/// `LARP_KILLS_GO_ON`) on a host (`host`: an AMD card; `default`: [`kills_go_on_default`]).
/// The form is for programs [`no_live_quads`] takes ([`translate_built`]), so the key has
/// nothing of the switch where it takes none of them: with `0`, on another card
/// ([`kills_go_on_elsewhere`]), with `LARP_NO_LIVE_QUADS` off, and unset on an RX 6000 card.
fn kills_go_on_key_of(no_live: bool, asked: &KillsGoOn, host: bool, default: bool) -> Option<String> {
    if !host || !no_live {
        return None;
    }
    asked.key(default)
}

/// `LARP_KILLS_GO_ON` as set on a host that does not take it (no AMD card): for the log, so
/// that a switch that changes nothing there says so.
pub fn kills_go_on_elsewhere() -> Option<String> {
    (!lower::host_is_amd()).then(|| kills_go_on().key(false)).flatten()
}

thread_local! {
    /// Why the last [`translate_built`] on this thread left its killed lanes leaving at the
    /// kill, if it did ([`live_quads_fell_back`]).
    static FELL_BACK: std::cell::Cell<Option<ShaderError>> = const { std::cell::Cell::new(None) };
}

/// Whether the last translation on this thread fell back to killed lanes leaving at the kill,
/// with the error of the attempt that had them go on; taken once.
pub fn live_quads_fell_back() -> Option<ShaderError> {
    FELL_BACK.take()
}

/// The kills of the last emission on this thread ([`emit`]) whose branch a lane takes by its
/// quad ([`structure::live_quad_sources`]): those where a quad with no live lane leaves, and
/// those where every lane goes on (the kill sits where a quad's lanes may be apart).
pub fn live_quads_lowered() -> [u32; 2] {
    lower::take_live_quads()
}

/// The host thread group of the last emission on this thread, where it ran a compute program
/// of one-wave groups as groups of two (`LARP_WIDEN_32_GROUPS`); `None` where it did not.
pub fn widened_group() -> Option<[u32; 3]> {
    bitcode::opt::widened_group()
}

/// The reads of another lane's value the last emission on this thread found the same as a
/// dominating one's and left out (`LARP_DEDUP_QUAD_LANES`).
pub fn lane_reads_deduped() -> u32 {
    bitcode::opt::lane_reads_deduped()
}

/// The kills of `container`'s pixel program whose killed lanes go on with their quad
/// ([`structure::live_quad_sources`]): mask operations whose result an `s_wqm` reads and whose
/// SCC a branch reads. Zero for any other program, and for one that does not build.
pub fn live_quad_kills(container: &[u8]) -> usize {
    let Ok(c) = Container::parse(container) else { return 0 };
    let Ok(native) = translated_program(&c) else { return 0 };
    if native.stage != HwStage::Ps {
        return 0;
    }
    let Ok(p) = crate::spill::build(&native) else { return 0 };
    let sources = structure::live_quad_sources(&p);
    let read: std::collections::HashSet<_> = p
        .blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.name().starts_with("s_cbranch_scc"))
        .filter_map(|i| i.read(ir::Reg::Scc))
        .collect();
    p.blocks
        .iter()
        .flat_map(|b| &b.insts)
        .filter(|i| i.write(ir::Reg::Scc).is_some_and(|s| read.contains(&s)))
        .filter(|i| i.writes.iter().any(|&(r, v)| matches!(r, ir::Reg::S(_)) && sources.contains(&v)))
        .count()
}

/// The instructions of `container`'s program that read other lanes as the console's lanes:
/// [pixel reads within a quad, compute samples with implicit derivatives, `ds_bpermute_b32` in a
/// compute wave of 64] ([`lower::lane_reads`]). Zeros for a program that does not build.
pub fn lane_reads(container: &[u8]) -> [usize; 3] {
    let Ok(c) = Container::parse(container) else { return [0; 3] };
    let Ok(native) = translated_program(&c) else { return [0; 3] };
    let Ok(p) = crate::spill::build(&native) else { return [0; 3] };
    lower::lane_reads(&p, native.stage, native.wave64)
}

/// [`translate_built`] of one structurisation.
fn translate_structured(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<HostShader, ShaderError> {
    // Structurisation first: tracing per-lane descriptors needs it (its
    // failure is reported after the earlier stages').
    let st = structure::structure(p);
    let res = resource::track(p, &native.layout, native.stage, st.as_ref().ok())?;
    let io = io::raise(p, native)?;
    let st = st?;
    emit(c, native, p, &st, &io, &res)
}

/// Emits a program whose earlier stages already ran.
pub fn emit(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    let _zone = larp_tracy::zone!("shader: emit");
    // `LARP_INTERP_HIGH_HALF` (report or 1): the program's f16 interpolations counted once.
    if interphigh::interp_high_half() != interphigh::InterpHigh::Off {
        interphigh::scan(by_hash::hash(c), native.stage, p);
    }
    // `LARP_F16_NATIVE` (report or 1): the narrowings of the form that stands, counted once.
    f16native::begin();
    let gone = by_hash::stripped_gone(c);
    let loops_open = by_hash::loops_open(c);
    let r = ir::with_gone(gone, || {
        ir::with_loops_open(loops_open, || match emit_forms(c, native, p, st, io, res) {
            // A descriptor only measured: once more with eight-dword loads taken for 2D
            // images ([`lower::with_measured_descriptors`]).
            Err(ShaderError::Unsupported { what, .. }) if what == lower::ONLY_DATA => {
                lower::with_measured_descriptors(|| emit_forms(c, native, p, st, io, res))
            }
            r => r,
        })
    });
    if f16native::f16_native() != f16native::F16Native::Off
        && let Ok(shader) = &r
    {
        f16native::settle(by_hash::hash(c), native.stage, &shader.dxil);
    }
    r
}

/// [`emit`]: the forms tried.
fn emit_forms(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<HostShader, ShaderError> {
    // (what an earlier program's lowering on this thread left behind)
    lower::take_needs();
    lower::take_live_quads();
    // the rules of this one program, for every form of it tried below
    let _rules = by_hash::enter(by_hash::rules(c));
    let hash = by_hash::hash(c);
    let _hash = by_hash::enter_hash(hash);
    // and its lowering details by its own hash ([`by_hash::Lowering`])
    let _lowering = by_hash::enter_lowering(by_hash::lowering(c));
    let chosen = choose_form(c, native, p, st, io, res)?;
    // Only the winning attempt matters. For instance, 2cc4c197ee29e291
    // discards an earlier attempt with a divergent barrier.
    let need_pairs = chosen.loop_barriers || chosen.split_lds_atomics;
    let paired = need_pairs.then(|| lane_pairs(c, native, p));
    let hazard = if chosen.loop_barriers {
        "a group barrier in a loop each lane leaves on its own"
    } else {
        "multiple returning LDS counter atomics"
    };
    paired_or_refused_for(Ok(chosen.shader), paired, hash, lower::host_max_wave() == 32, hazard)
}

/// Keep the pairing decisions attached to their form through widening and retries.
/// They need not be serialized or carried across translations on a worker.
struct Form {
    shader: HostShader,
    loop_barriers: bool,
    split_lds_atomics: bool,
}

impl Form {
    fn resolved(shader: HostShader) -> Self {
        Self {
            shader,
            loop_barriers: false,
            split_lds_atomics: false,
        }
    }
}

fn one_console_wave(native: &NativeProgram) -> bool {
    native.wave64
        && matches!(native.io, crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64)
}

/// Adapted from LarpCity #6131 and #6509. Never use a known unsafe split form on a
/// 32-lane host. Preserve the existing fallback on a 64-lane host trying its 32-lane retry.
#[cfg(test)]
fn paired_or_refused(
    chosen: Result<HostShader, ShaderError>,
    paired: Option<Result<(HostShader, Option<u32>), ShaderError>>,
    hash: u64,
    host_wave32: bool,
) -> Result<HostShader, ShaderError> {
    paired_or_refused_for(
        chosen,
        paired,
        hash,
        host_wave32,
        "a group barrier in a loop each lane leaves on its own",
    )
}

fn paired_or_refused_for(
    chosen: Result<HostShader, ShaderError>,
    paired: Option<Result<(HostShader, Option<u32>), ShaderError>>,
    hash: u64,
    host_wave32: bool,
    hazard: &str,
) -> Result<HostShader, ShaderError> {
    let why = match paired {
        None => return chosen,
        Some(Ok((shader, wave))) if wave != Some(64) => return Ok(shader),
        Some(_) if !host_wave32 => return chosen,
        Some(Err(e @ ShaderError::Unsupported { what: lower::ONLY_DATA, .. })) => return Err(e),
        Some(Ok(_)) => "the paired form asks for 64-lane waves".to_owned(),
        Some(Err(ShaderError::Unsupported { what, .. })) => what.to_owned(),
        Some(Err(e)) => e.to_string(),
    };
    Err(ShaderError::Unsupported {
        offset: 0,
        what: kept_text(format!(
            "program {hash:016x}: {hazard}, in a group of one \
             console wave run as two 32-lane host waves; lane pairs refused: {why}"
        )),
    })
}

/// `text` as the `&'static str` a [`ShaderError`] holds: each distinct text is allocated once
/// and kept for the life of the process (one per program [`paired_or_refused`] refuses).
fn kept_text(text: String) -> &'static str {
    static KEPT: std::sync::Mutex<std::collections::BTreeSet<&'static str>> =
        std::sync::Mutex::new(std::collections::BTreeSet::new());
    let mut kept = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(&known) = kept.get(text.as_str()) {
        return known;
    }
    let new: &'static str = Box::leak(text.into_boxed_str());
    kept.insert(new);
    new
}

/// A descriptor used only as data is the one refusal that `emit` retries with
/// measured descriptors. Preserve its original location across unsuccessful forms.
fn lane_pair_data_refusal(
    paired: &Result<(HostShader, Option<u32>), ShaderError>,
) -> Option<(usize, &'static str)> {
    match paired {
        Err(ShaderError::Unsupported { offset, what }) if *what == lower::ONLY_DATA => Some((*offset, *what)),
        _ => None,
    }
}

fn settled<T>(r: Result<T, ShaderError>, paired_err: Option<(usize, &'static str)>) -> Result<T, ShaderError> {
    match (r, paired_err) {
        (Err(ShaderError::Unsupported { .. }), Some((offset, what))) => Err(ShaderError::Unsupported { offset, what }),
        (r, _) => r,
    }
}

fn choose_form(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<Form, ShaderError> {
    // A program named in [`by_hash`]: each host wave as a wave of its own, where its wave-wide
    // values are the allocation idiom's ([`lower::wave_local`]), before the form that has the
    // two host waves exchange them.
    if by_hash::rule(c) == Some(by_hash::Rule::LocalWaves)
        && native.stage == HwStage::Cs
        && native.wave64
        && host_uses_wave32()
        && lower::wave_local(p, st).is_ok()
    {
        let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
        if matches!(&local, Ok((_, wave)) if *wave != Some(64)) {
            return local.map(|(shader, _)| shader);
        }
    }
    let original = emit_program(c, native, p, st, io, res);
    let original_needs = lower::take_needs();
    // A console wave64 compute program on a host of 32-lane waves that
    // still needs 64 lanes, or whose cross-lane code sits where not every
    // lane runs: once more with its early-outs left out
    // ([`ir::without_early_outs`]), which is what usually keeps the whole
    // body from being a block every lane runs.
    let stuck = match &original {
        Ok((_, wave)) => *wave == Some(64),
        Err(ShaderError::Unsupported { what, .. }) => lower::needs_every_lane(what),
        Err(_) => false,
    };
    // (a mask with lanes elsewhere is only helped by the exact forms: not by each half-wave
    // on its own)
    let exact_only = matches!(&original, Err(ShaderError::Unsupported { what, .. }) if *what == lower::MASK_ELSEWHERE);
    let mut paired_err = None;
    if stuck && native.stage == HwStage::Cs && native.wave64 && host_uses_wave32() {
        let done = |r: &Result<(Form, Option<u32>), ShaderError>| matches!(r, Ok((_, wave)) if *wave != Some(64));
        // A program named in [`by_hash`]: as the console runs it, two console lanes to a
        // host thread ([`lane_pairs`]).
        if by_hash::rule(c) == Some(by_hash::Rule::LanePairs) {
            let paired = lane_pairs(c, native, p);
            if matches!(&paired, Ok((_, wave)) if *wave != Some(64)) {
                return paired.map(|(shader, _)| Form::resolved(shader));
            }
            paired_err = lane_pair_data_refusal(&paired);
        }
        // Each host wave as a wave of its own (`lower::with_local_waves`),
        // for programs still stopped where not every lane runs. Where the
        // wave operations are the allocation idiom ([`lower::wave_local`])
        // that is exact. Other programs are taken the same way last of all,
        // each half-wave giving its own results (approximate: a tile-wide
        // result becomes two half-tile ones).
        let idiom = |p: &ir::Program, st: &structure::Structured| match lower::wave_local(p, st) {
            Ok(()) => true,
            Err(_) => false,
        };
        // The program in two other forms: without its early-outs, and
        // without any branch that only skips code no lane is left for.
        let form = |p: Option<ir::Program>| {
            p.and_then(|p| {
                let st = structure::structure(&p).ok()?;
                let io = io::raise(&p, native).ok()?;
                let res = resource::track(&p, &native.layout, native.stage, Some(&st)).ok()?;
                Some((p, st, io, res))
            })
        };
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), and the two host
        // waves exchange there.
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWide) {
            let again = widen(c, native, p, false);
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        // A program named in [`by_hash`]: as the console runs it. No skip is left out (a
        // lane the console keeps out of a region stays out of it), the per-lane branches
        // around its cross-lane code are the whole wave's ([`widen`]), the two host waves
        // exchange there, and first-lane reads of values made of scalars need no exchange
        // ([`lower::with_made`]).
        if by_hash::rule(c) == Some(by_hash::Rule::WaveWideMade) {
            let again = lower::with_made(|| widen(c, native, p, false));
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        let forms = [form(ir::without_early_outs(p)), form(ir::without_skips(p, false))];
        for f in &forms {
            if let Some((p, st, io, res)) = f {
                let again = emit_program(c, native, p, st, io, res);
                if done(&again) {
                    return again.map(|(shader, _)| shader);
                }
            }
        }
        // exact first: each host wave on its own where that is exact (the idiom, every
        // form; no barriers), then the other exact forms; then approximate
        for exact in [true, false] {
            if !exact {
                // Before anything approximate, the exact forms that cost group barriers.
                // Every skip left out that the code after it cannot see
                // ([`ir::without_skips`], `deep`): most of the body is then code every
                // lane runs, where the two host waves can exchange.
                let deep = form(ir::without_skips(p, true));
                if let Some((p, st, io, res)) = &deep {
                    let again = emit_program(c, native, p, st, io, res);
                    if done(&again) {
                        return again.map(|(shader, _)| shader);
                    }
                }
                // A program named in [`by_hash`]: as the console runs it. The branches around
                // its wave-wide values are taken by the whole console wave ([`widen`], on the
                // program as it is: no skip is left out, so a wave with no lane left for a
                // region stays out of it as on the console), and the two host waves exchange
                // those values there.
                if by_hash::rule(c) == Some(by_hash::Rule::ConsoleBranches) {
                    let again = lower::with_console_branches(|| widen(c, native, p, true));
                    if done(&again) {
                        return again.map(|(shader, _)| shader);
                    }
                }
            }
            if exact_only {
                continue;
            }
            // The program as it is before its other forms: a host wave on
            // its own may leave at an early-out as the console's wave does,
            // so nothing is gained by leaving the early-outs out, and
            // without them the lanes and groups the console drops after a
            // few loads walk every loop on whatever their records hold
            // (CS_Prop_BatchCull and CS_Tree_BatchCull: counts and offsets
            // read from the heap, in loops nested three deep).
            if idiom(p, st) == exact {
                let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                if done(&local) {
                    return local.map(|(shader, _)| shader);
                }
            }
            for f in &forms {
                if let Some((p, st, io, res)) = f
                    && idiom(p, st) == exact
                {
                    let local = lower::with_local_waves(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
                        return local.map(|(shader, _)| shader);
                    }
                }
            }
        }
        if !exact_only {
            // Last: every mask and lane read per host wave.
            for f in &forms {
                if let Some((p, st, io, res)) = f {
                    let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
                    if done(&local) {
                        return local.map(|(shader, _)| shader);
                    }
                }
            }
            let local = lower::with_local_waves_any(|| emit_program(c, native, p, st, io, res));
            if done(&local) {
                return local.map(|(shader, _)| shader);
            }
        }
        // Last of all: the per-lane branches around the places still stopped taken as the
        // console takes them, by the whole wave at once ([`widen`]), at two group barriers per
        // such branch, for a program every other form left at 64 lanes. It comes after every
        // other form because it puts group barriers inside branches and loops, and four runs
        // lost the card in a submission of two programs that had just moved to it
        // (`ptfx_CS_lightAtlas_Sprite` and `_Trail`); those programs are taken by an earlier
        // form and never get here. A program left at 64 lanes is refused by a host of 32-lane
        // waves (its pipeline fails, E_INVALIDARG on an RTX 5070), so it never runs either
        // way. On an RTX 5070 this brings `CS_Tiling_Generate_Opaque` and `CS_Visibility` to
        // 32 lanes.
        let deep = form(ir::without_skips(p, true));
        let bases = [
            deep.as_ref().map(|f| &f.0),
            forms[1].as_ref().map(|f| &f.0),
            forms[0].as_ref().map(|f| &f.0),
            Some(p),
        ];
        if let Some(base) = bases.into_iter().flatten().next() {
            let again = widen(c, native, base, false);
            if done(&again) {
                return again.map(|(shader, _)| shader);
            }
        }
        if matches!(&original, Ok((_, Some(64)))) {
            if ir::stall_guard_off() {
                ir::note_still_wide();
            } else {
                // Decide on lane pairing once, after selecting the winning retry.
                // Otherwise a refused pairing here can be hidden by the original
                // wave64 form, even when the refusal would trigger a descriptor retry.
                let (again, wide) = ir::without_stall_guard(|| {
                    lower::take_needs();
                    lower::take_live_quads();
                    choose_form(c, native, p, st, io, res)
                });
                if again.is_ok() && !wide {
                    return again;
                }
            }
        }
    }
    // SCC of a mask operation joined with a scalar test behind a per-lane skip (the 32-lane
    // trace programs), or a scalar descriptor joined there (`lower::Lower::split_join`): right
    // once the wave takes that skip together ([`widen_seeded`]; the lowering has named the
    // skipped blocks).
    let mut deferred_split_joins = false;
    let original = match original {
        Err(ShaderError::Unsupported { offset, what })
            if native.stage == HwStage::Cs && what == lower::LANE_MASK =>
        {
            let again = widen_seeded(
                c,
                native,
                p,
                st,
                io,
                res,
                Err(ShaderError::Unsupported { offset, what }),
                &original_needs,
            );
            match again {
                Ok(_) => again,
                Err(ShaderError::Unsupported { what: w, .. })
                    if w != lower::LANE_MASK && !threading::constant_edges(p, st).is_empty() =>
                {
                    deferred_split_joins = true;
                    again
                }
                // (a descriptor joined after a per-lane skip: each lane's own, non-uniform,
                // rather than no translation)
                Err(_) => lower::with_split_joins(|| emit_program(c, native, p, st, io, res)),
            }
        }
        other => other,
    };
    let original = original.map(|(shader, _)| shader);
    // Retry unsupported programs only. Threading can separate an unknown
    // register value from its apparent use on a mutually exclusive path.
    if !matches!(original, Err(ShaderError::Unsupported { .. })) {
        return settled(original, paired_err);
    }
    let edges = threading::constant_edges(p, st);
    if edges.is_empty() {
        return settled(original, paired_err);
    }
    let threaded = (|| -> Result<Form, ShaderError> {
        let tp = ir::thread_edges(p, &edges)?;
        let tst = structure::structure(&tp)?;
        let tio = io::raise(&tp, native)?;
        let tres = resource::track(&tp, &native.layout, native.stage, Some(&tst))?;
        lower::take_needs();
        let attempt = emit_program(c, native, &tp, &tst, &tio, &tres);
        let tneeds = lower::take_needs();
        let out = match attempt {
            // (a descriptor joined after a per-lane skip, as above: widened where possible in a
            // compute program, else each lane's own rather than no translation)
            Err(ShaderError::Unsupported { offset, what }) if what == lower::LANE_MASK => {
                if native.stage == HwStage::Cs {
                    widen_seeded(
                        c,
                        native,
                        &tp,
                        &tst,
                        &tio,
                        &tres,
                        Err(ShaderError::Unsupported { offset, what }),
                        &tneeds,
                    )
                    .or_else(|_| {
                        lower::with_split_joins(|| emit_program(c, native, &tp, &tst, &tio, &tres))
                    })
                } else {
                    lower::with_split_joins(|| emit_program(c, native, &tp, &tst, &tio, &tres))
                }
            }
            r => r,
        };
        out.map(|(shader, _)| shader)
    })();
    if threaded.is_err() && deferred_split_joins {
        let split = lower::with_split_joins(|| emit_program(c, native, p, st, io, res));
        return settled(split.map(|(shader, _)| shader), paired_err);
    }
    settled(threaded, paired_err)
}

#[cfg(test)]
thread_local! {
    /// How many branches the last [`widen`] on this thread took wave-wide, for tests.
    pub(super) static WIDENED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// How many widened `emit_program` iterations the last [`widen`] on this thread ran, for tests.
    pub(super) static WIDEN_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What [`widen`] stops with for a group barrier in a widened branch's region in a thread group
/// of several console waves.
const BARRIER_IN_WIDE: ShaderError = ShaderError::Unsupported {
    offset: 0,
    what: "a group barrier in a wave-wide branch in a thread group of several console waves",
};

/// Whether a group barrier (`s_barrier`) of `p` stands in the region of one of the branches
/// `wide` names (closing those IR blocks); where the regions are not known (an indirect exit),
/// whether `p` has a group barrier at all.
fn barrier_in_wide(
    p: &ir::Program,
    st: &structure::Structured,
    wide: &std::collections::HashSet<usize>,
) -> bool {
    let barrier = |blk: &ir::Block| blk.insts.iter().any(|i| i.name() == "s_barrier");
    if wide.is_empty() || !p.blocks.iter().any(barrier) {
        return false;
    }
    let Some(regions) = lower::branch_regions(st, true) else {
        return true;
    };
    regions.iter().filter(|(b, _)| wide.contains(b)).any(|(_, region)| {
        region
            .iter()
            .enumerate()
            .any(|(blk, &inside)| inside && p.blocks.get(blk).is_some_and(barrier))
    })
}

/// `p` (a console wave64 compute program on a host of 32-lane waves) with the per-lane
/// branches around its cross-lane code taken wave-wide ([`structure::structure_wide`]): the
/// lowering names the blocks where the two host waves must meet and could not
/// (`lower::take_needs`), the branches whose regions hold them are widened, and so on until
/// it translates or a branch cannot be widened. Only where a thread group is one console
/// wave: with several, the waves of a group would decide differently and a barrier inside
/// such a branch would wait for threads that never come.
///
/// A program whose console waves are the host's (the first arm below) is taken wave-wide in
/// a group of several waves too: each wave then takes a widened branch on its own, as the
/// console's waves do, and nothing has the waves meet. That holds only while no group
/// barrier (`s_barrier`) of the program stands in a widened branch's region: a wave that does
/// not enter would leave the others waiting there. Such a program is not widened
/// ([`BARRIER_IN_WIDE`]); `emit_forms` then goes on with the program's other forms.
///
/// `per_lane_resources`: the resources are tracked on the per-lane form of the program
/// instead of the widened one. A waterfall loop is proven on what a lane knows where it
/// enters the loop ([`resource::track`]); inside a widened branch a lane knows nothing of
/// its own EXEC bit, the proof fails, and the loop's first-lane read would be exchanged
/// between the host waves inside a loop each lane leaves on its own. The loop is the same
/// console code either way: a lane in EXEC is served on the pass that reads its own value,
/// and a lane outside EXEC (which the per-lane form does not bring there) has every
/// instruction of the loop masked off and leaves after one pass.
fn widen_can_run(native: &NativeProgram) -> Result<(), ShaderError> {
    const NOT: ShaderError = ShaderError::Unsupported {
        offset: 0,
        what: "wave-wide branches in a thread group of several console waves",
    };
    match native.io {
        // (a program whose waves are the host's meets no one: no barrier, any group)
        crate::native::StageIo::Cs(_) if !(native.wave64 && host_uses_wave32()) => Ok(()),
        crate::native::StageIo::Cs(cs) if cs.threads.iter().product::<u32>() == 64 => Ok(()),
        _ => Err(NOT),
    }
}

/// [`widen`] seeded from an already-run per-lane attempt `(st, io, res)` that left `initial_needs`:
/// skips re-running the un-widened `wide = {}` iteration and reuses `io`.
#[allow(clippy::too_many_arguments)]
fn widen_seeded(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
    initial: Result<(Form, Option<u32>), ShaderError>,
    initial_needs: &[usize],
) -> Result<(Form, Option<u32>), ShaderError> {
    widen_can_run(native)?;
    if initial_needs.is_empty() {
        #[cfg(test)]
        {
            WIDENED.set(0);
            WIDEN_PASSES.set(0);
        }
        return initial;
    }
    let wide: std::collections::HashSet<usize> =
        lower::branches_around_of(p, st, res, initial_needs)
            .unwrap_or_default()
            .into_iter()
            .collect();
    if wide.is_empty() {
        #[cfg(test)]
        {
            WIDENED.set(0);
            WIDEN_PASSES.set(0);
        }
        return initial;
    }
    widen_loop(c, native, p, io, None, wide)
}

fn widen(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    per_lane_resources: bool,
) -> Result<(Form, Option<u32>), ShaderError> {
    widen_can_run(native)?;
    let io = io::raise(p, native)?;
    let per_lane = if per_lane_resources {
        let st = structure::structure(p)?;
        Some(resource::track(p, &native.layout, native.stage, Some(&st))?)
    } else {
        None
    };
    widen_loop(
        c,
        native,
        p,
        &io,
        per_lane.as_ref(),
        std::collections::HashSet::new(),
    )
}

fn widen_loop(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    io: &io::Io,
    per_lane: Option<&resource::Resources>,
    mut wide: std::collections::HashSet<usize>,
) -> Result<(Form, Option<u32>), ShaderError> {
    // (a thread group of several console waves: see above)
    let several_waves = match native.io {
        crate::native::StageIo::Cs(cs) => {
            cs.threads.iter().product::<u32>() > if native.wave64 { 64 } else { 32 }
        }
        _ => false,
    };
    #[cfg(test)]
    let mut passes = 0usize;
    loop {
        #[cfg(test)]
        {
            passes += 1;
        }
        let st = structure::structure_wide(p, &wide)?;
        if several_waves && barrier_in_wide(p, &st, &wide) {
            return Err(BARRIER_IN_WIDE);
        }
        let tracked;
        let res = match per_lane {
            Some(res) => res,
            None => {
                tracked = resource::track(p, &native.layout, native.stage, Some(&st))?;
                &tracked
            }
        };
        lower::take_needs();
        let r = emit_program(c, native, p, &st, io, res);
        let needs = lower::take_needs();
        // (or translated for 64-lane waves still: shared memory read and written where not
        // every lane runs, whose blocks the lowering names too)
        let stuck = !needs.is_empty()
            && (matches!(&r, Err(ShaderError::Unsupported { what, .. })
                if lower::needs_every_lane(what) || *what == lower::LANE_MASK)
                || matches!(&r, Ok((_, Some(64)))));
        if !stuck {
            // The console-wave form ([`lower::with_made`]) gives every thread the console
            // wave's scalars only if none written where some lanes run is read where the
            // others run too (a thread that skipped the writer would hold another value):
            // refused otherwise.
            if lower::made_on() && r.is_ok() {
                let escapes = lower::scalar_escapes(p, &st);
                if escapes.is_none_or(|e| !e.is_empty()) {
                    return Err(ShaderError::Unsupported {
                        offset: 0,
                        what: "a scalar written where some lanes run, read where the others run",
                    });
                }
            }
            #[cfg(test)]
            {
                WIDENED.set(wide.len());
                WIDEN_PASSES.set(passes);
            }
            return r;
        }
        let more: Vec<usize> = lower::branches_around_of(p, &st, res, &needs)
            .unwrap_or_default()
            .into_iter()
            .filter(|b| !wide.contains(b))
            .collect();
        if more.is_empty() {
            #[cfg(test)]
            {
                WIDENED.set(wide.len());
                WIDEN_PASSES.set(passes);
            }
            return r;
        }
        wide.extend(more);
    }
}

/// The bits of a corner's vertex index in a mesh primitive export. The hardware's export
/// gives each corner ten bits: a 9-bit index and above it the corner's edge flag (bits 9,
/// 19 and 29), which is no part of the index. `LARP_MESH_EDGE_FLAGS=1` reads it so;
/// without it all ten bits are taken as the index, and a primitive with an edge flag set
/// names a vertex past the declared count and is culled.
fn corner_index_mask() -> u32 {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var_os("LARP_MESH_EDGE_FLAGS").is_some_and(|v| v == "1")) {
        0x1FF
    } else {
        0x3FF
    }
}

/// A console wave64 compute program for a host of 32-lane waves, exact and without a group
/// barrier in its body: the program as the console runs it, each host thread running two
/// console lanes.
///
/// Every branch on a lane mask is taken by the whole wave ([`structure::structure_wide`]
/// with all of them), so the lanes of a wave stay together from the first instruction to the
/// last as on the console, EXEC is a guard on each vector instruction, and a scalar register
/// holds the wave's one value. Lowered as for a host of 64-lane waves, that is the console's
/// program lane for lane. [`lower::with_lane_pairs`] then gives each host thread lanes `n` and
/// `n + 32` of a console wave: a host wave of 32 holds all 64, and a ballot, a reduction, a
/// first-lane read is the console wave's without anything crossing between host waves.
///
/// For a thread group of whole console waves that uses no group memory (the console waves of
/// a group then share nothing; each is a host wave of the group's `threads / 2` host
/// threads). A single console wave may also use group memory, since both lanes
/// of each pair access it in console instruction order within one host wave.
fn lane_pairs(c: &Container, native: &NativeProgram, p: &ir::Program) -> Result<(HostShader, Option<u32>), ShaderError> {
    let per_lane = structure::structure(p)?;
    let wide: std::collections::HashSet<usize> =
        (0..p.blocks.len()).filter(|&b| per_lane.wave_any.get(b).copied().flatten().is_some()).collect();
    let st = structure::structure_wide(p, &wide)?;
    let io = io::raise(p, native)?;
    let res = resource::track(p, &native.layout, native.stage, Some(&st))?;
    lower::take_needs();
    let r = lower::with_lane_pairs(|| emit_program(c, native, p, &st, &io, &res));
    lower::take_needs();
    r.map(|(form, wave)| (form.shader, wave))
}

/// The translated program, and the wave size it requires of the host.
fn emit_program(
    c: &Container,
    native: &NativeProgram,
    p: &ir::Program,
    st: &structure::Structured,
    io: &io::Io,
    res: &resource::Resources,
) -> Result<(Form, Option<u32>), ShaderError> {
    let sig = |fourcc| -> Result<Vec<container::SigElement>, ShaderError> {
        match c.part(fourcc) {
            Some(part) => signature(part.data),
            None => Ok(Vec::new()),
        }
    };
    let pixel = native.stage == HwStage::Ps;
    let mut inputs = sig(FourCC::ISG1)?;
    let mut outputs = sig(FourCC::OSG1)?;
    // Interpolation as the console container's PSV0 declares it, falling back
    // to DXC's defaults when no PSV0 is present; pixel inputs that are read
    // also get the mode their barycentrics say.
    let psv_modes = c
        .part(FourCC::PSV0)
        .and_then(|p| psv_interps(p.data, pixel));
    let interpolated = if pixel { &mut inputs } else { &mut outputs };
    for e in interpolated {
        let from_psv = psv_modes.as_ref().and_then(|m| {
            let key = match e.row {
                Some(r) => (true, r, e.col, 0),
                None => (false, 0, 0, e.kind),
            };
            m.get(&key).copied().filter(|&mode| mode != 0)
        });
        e.interp = from_psv.unwrap_or(match (e.kind, e.comp) {
            (3, _) => 4,
            // Constant, as DXC declares it (the AMD compiler crashed on a
            // front face without a mode).
            (13, _) => 1,
            // Until a read says which mode (`lower`).
            (28, _) => 2,
            (0 | 6 | 7, 9) => 2,
            (0, _) => 1,
            _ => 0,
        });
    }
    // With a conservative depth output (SV_DepthLessEqual, GreaterEqual) DXIL
    // wants the position centroid (or per sample), as DXC declares it then.
    if pixel && outputs.iter().any(|e| matches!(e.kind, 18 | 19)) {
        for e in inputs.iter_mut().filter(|e| e.kind == 3) {
            if !matches!(e.interp, 5 | 7) {
                e.interp = 5;
            }
        }
    }
    // Per-primitive outputs are constant. The console never exports a
    // primitive id or cull flag a mesh shader writes (it culls with the
    // primitive export), so those rows are left out.
    let mut prims = sig(FourCC::PSG1)?;
    prims.retain(|e| !matches!(e.kind, 10 | 30));
    for e in &mut prims {
        e.interp = 1;
    }
    // A mesh group's id arrives multiplied by max(threads, vertices,
    // primitives) (the code divides by that); the thread count is in PSV0
    // from runtime info version 2 on.
    // shortcut: older containers fall back to the group's lane count, right
    // when the HLSL group fills its waves (the title's do).
    let mesh_stride = match &native.io {
        crate::native::StageIo::Ms(ms) => {
            let psv = c.part(FourCC::PSV0).map(|p| p.data);
            let threads = psv
                .filter(|d| crate::dxbc::u32_at(d, 0).is_ok_and(|n| n >= 48))
                .and_then(|d| crate::dxbc::u32_at(d, 4 + 36).ok());
            threads.map_or(ms.threads, |t| {
                t.max(ms.max_vertices).max(ms.max_primitives)
            })
        }
        _ => 0,
    };
    let parts = lower::Parts {
        native,
        p,
        st,
        io,
        res,
        inputs,
        outputs,
        prims,
        mesh_stride,
    };
    // By hash (larp-more-better v0.6.3, GPL-3.0-or-later): the programs whose idle lanes keep
    // their LDS reads and raw buffer loads inside the views, and whose waterfall lane reads are
    // served from LDS snapshots. Every other program is lowered as before.
    let mut l = lower::with_idle_lds_reads(by_hash::idle_lds_reads(c), || {
        lower::with_idle_raw_loads(by_hash::idle_raw_loads(c), || {
            lower::with_snapshot_lane_reads(by_hash::snapshot_lane_reads(c), || {
                lower::with_first_bits_of_nothing(by_hash::first_bits_of_nothing(c), || lower::lower(&parts))
            })
        })
    })?;
    f16native::attempt(&l.dxil, std::mem::take(&mut l.f16_sites));
    let wave_size = l.wave_size;
    let shader = HostShader {
        stage: native.stage,
        dxil: l.dxil,
        user_data: l.user_data,
        static_samplers: l
            .samplers
            .iter()
            .enumerate()
            .map(|(n, &w)| {
                let mut s = StaticSampler::from_words(w);
                if l.cmp_samplers >> n & 1 != 0 {
                    s.filter |= 0x80;
                }
                s
            })
            .collect(),
        samplers: l.samplers,
        root_cbvs: l.root_cbvs,
        root_srvs: l.root_srvs,
        root_uavs: l.root_uavs,
        root_indexed_views: res.root_indexed_views.clone(),
        half_views: l.half_views,
        half_accesses: l.half_accesses,
        lds_meetings: l.lds_meetings,
        constant_reads: l.constant_reads,
        slot_views: l.slot_views,
        promoted_cbvs: l.promoted_cbvs,
        promoted_srvs: l.promoted_srvs,
        promoted_table_srvs: l.promoted_table_srvs,
        promoted_bundle: l.promoted_bundle,
        promoted_samplers: l.promoted_samplers,
        promoted_table_uavs: l.promoted_table_uavs,
        raw_uav_shift_base: l.raw_uav_shift_base,
        packed_shifts: l.packed_shifts,
    };
    Ok((
        Form {
            shader,
            loop_barriers: l.loop_barriers,
            split_lds_atomics: l.split_lds_atomics,
        },
        wave_size,
    ))
}

/// Per-element interpolation modes from a console container's `PSV0` part,
/// keyed by `(allocated, row, col, unallocated_kind)`.
fn psv_interps(
    d: &[u8],
    inputs: bool,
) -> Option<std::collections::HashMap<(bool, u32, u8, u8), u8>> {
    use crate::dxbc::u32_at;
    let info_sz = u32_at(d, 0).ok()? as usize;
    if info_sz < 36 || 4 + info_sz > d.len() {
        return None;
    }
    let in_el = usize::from(*d.get(4 + 28)?);
    let out_el = usize::from(*d.get(4 + 29)?);
    let mut pos = 4 + info_sz;
    let res_cnt = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if res_cnt > 0 {
        let res_sz = u32_at(d, pos).ok()? as usize;
        pos = pos.checked_add(4)?.checked_add(res_cnt.checked_mul(res_sz)?)?;
    }
    let str_len = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(str_len)?;
    let idx_cnt = u32_at(d, pos).ok()? as usize;
    pos = pos.checked_add(4)?.checked_add(idx_cnt.checked_mul(4)?)?;
    if pos >= d.len() {
        return Some(std::collections::HashMap::new());
    }
    let el_sz = u32_at(d, pos).ok()? as usize;
    pos += 4;
    if el_sz < 14 {
        return None;
    }
    let (start, count) = if inputs { (0, in_el) } else { (in_el, out_el) };
    let end = start.checked_add(count)?;
    if pos.checked_add(end.checked_mul(el_sz)?)? > d.len() {
        return None;
    }
    let mut out = std::collections::HashMap::with_capacity(count);
    for k in start..end {
        let e = &d[pos + k * el_sz..pos + (k + 1) * el_sz];
        let alloc = e[10] >> 6 & 1 != 0;
        let key = if alloc {
            (true, u32::from(e[9]), (e[10] >> 4) & 3, 0)
        } else {
            (false, 0, 0, e[11])
        };
        out.insert(key, e[13]);
    }
    Some(out)
}

/// The rows of an `ISG1`/`OSG1` part.
fn signature(part: &[u8]) -> Result<Vec<container::SigElement>, ShaderError> {
    use crate::dxbc::u32_at;
    let count = u32_at(part, 0)? as usize;
    let base = u32_at(part, 4)? as usize;
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let at = base + 32 * i;
        let name_at = u32_at(part, at + 4)? as usize;
        let name = part
            .get(name_at..)
            .and_then(|s| s.split(|&b| b == 0).next())
            .ok_or(ShaderError::Malformed("signature name out of bounds"))?;
        let mask = *part
            .get(at + 24)
            .ok_or(ShaderError::Malformed("truncated"))?;
        if u32_at(part, at + 28)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a minimum-precision signature element",
            });
        }
        if u32_at(part, at)? != 0 {
            return Err(ShaderError::Unsupported {
                offset: 0,
                what: "a signature element of another stream",
            });
        }
        let kind = match u32_at(part, at + 12)? {
            0 => 0,
            1 => 3,
            2 => 6,
            3 => 7,
            4 => 4,
            5 => 5,
            6 => 1,
            7 => 10,
            8 => 2,
            9 => 13,
            10 => 12,
            64 => 16,
            65 => 17,
            66 => 14,
            67 => 19,
            68 => 18,
            69 => 20,
            70 => 15,
            23 => 28, // barycentrics
            25 => 30, // cull primitive
            _ => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: "a system value in the signature",
                });
            }
        };
        // 16-bit elements are declared 32-bit; reading or writing one
        // converts (16-bit values travel packed on the console).
        let raw = u32_at(part, at + 16)?;
        let comp = match (kind, raw) {
            // DXIL declares the front face a uint (the validator insists).
            (13, _) => 5,
            (_, 1 | 4) => 5,
            (_, 2 | 5) => 4,
            (_, 3 | 6) => 9,
            (_, c) => {
                return Err(ShaderError::Unsupported {
                    offset: 0,
                    what: match c {
                        0 => "a signature element of unknown type",
                        _ => "a 64-bit signature element",
                    },
                });
            }
        };
        let register = u32_at(part, at + 20)?;
        out.push(container::SigElement {
            name: String::from_utf8_lossy(name).into_owned(),
            index: u32_at(part, at + 8)?,
            kind,
            comp,
            interp: 0,
            row: (register != u32::MAX).then_some(register),
            col: mask.trailing_zeros().min(3) as u8,
            cols: mask.count_ones().max(1) as u8,
            usage: 0,
            half: (4..=6).contains(&raw),
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------------------------------
// Wave 4 switches and hooks, ported from larp-more-better v0.6.3 (GPL-3.0-or-later): native
// 16-bit floats, the NVIDIA uniform datapath (ULDC), the bitcode passes' switches, constant
// folded twins and store provenance.
//
// Every switch is read once from its `LARP_...` variable (each one in [`crate::SWITCHES`], so a
// kept translation is keyed by it) and can be overridden for the current thread with its
// `with_...` form (tests, and the host's retries). Values: `0`, `off`, `false`, `no` turn a
// switch off and `1`, `on`, `true`, `yes` turn it on; anything else (or unset) keeps its default.
// ---------------------------------------------------------------------------------------------

/// A switch value: `Some(false)` for `0`/`off`/`false`/`no`, `Some(true)` for
/// `1`/`on`/`true`/`yes` (any case, trimmed), `None` for anything else or unset.
fn wave4_switch_value(raw: Option<&str>) -> Option<bool> {
    match raw?.trim().to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" => Some(false),
        "1" | "on" | "true" | "yes" => Some(true),
        _ => None,
    }
}

/// [`wave4_switch_value`] of `raw`, `default` where it says neither.
fn wave4_switch_or(raw: Option<&str>, default: bool) -> bool {
    wave4_switch_value(raw).unwrap_or(default)
}

/// Defines a read-once switch `$get` (with a thread override `$with`) over `$key`.
macro_rules! wave4_switch {
    ($(#[$doc:meta])* $get:ident, $with:ident, $ovr:ident, $key:literal, $default:expr) => {
        thread_local! {
            static $ovr: std::cell::Cell<Option<bool>> = const { std::cell::Cell::new(None) };
        }
        $(#[$doc])*
        pub fn $get() -> bool {
            if let Some(v) = $ovr.get() {
                return v;
            }
            static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
            *ON.get_or_init(|| wave4_switch_or(std::env::var($key).ok().as_deref(), $default))
        }
        #[doc = concat!("Runs `f` with [`", stringify!($get), "`] taken as `on` on this thread.")]
        pub fn $with<R>(on: bool, f: impl FnOnce() -> R) -> R {
            crate::with_translation_setting(&$ovr, Some(on), f)
        }
    };
}

// --- Native 16-bit floats (`LARP_NATIVE_F16`, `LARP_E3_NATIVE_F16_EXT`, `LARP_F16_SSA`) --------

/// Whether the host device supports SM 6.2 native 16-bit shader operations
/// (`D3D12_FEATURE_DATA_D3D12_OPTIONS4::Native16BitShaderOpsSupported`):
/// 0 unknown (an offline translator: taken as no), 1 yes, 2 no.
static HOST_NATIVE_16BIT: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// Records whether the host device supports native 16-bit shader operations. The host calls
/// this once, before the first translation (a kept translation is keyed by the device).
pub fn set_host_native_16bit(on: bool) {
    HOST_NATIVE_16BIT.store(if on { 1 } else { 2 }, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the host device reported native 16-bit shader operations ([`set_host_native_16bit`]).
pub fn host_native_16bit() -> bool {
    HOST_NATIVE_16BIT.load(std::sync::atomic::Ordering::Relaxed) == 1
}

wave4_switch!(
    /// `LARP_NATIVE_F16` (default on; `0`/`off` disables) as set, before the host's capability:
    /// see [`native_f16`].
    native_f16_requested, with_native_f16, NATIVE_F16_OVR, "LARP_NATIVE_F16", true
);

wave4_switch!(
    /// `LARP_E3_NATIVE_F16_EXT` (default on): with [`native_f16`], the expanded native `half`
    /// forms (FMA, min/max, min3/max3, rounding, `rcp`/`sqrt`/`rsq`) besides the basic add, sub
    /// and mul.
    e3_native_f16_ext_enabled, with_e3_native_f16_ext, E3_NATIVE_F16_EXT_OVR, "LARP_E3_NATIVE_F16_EXT", true
);

wave4_switch!(
    /// `LARP_F16_SSA` (default off; opt-in): packed 16-bit registers carried through loops and
    /// selects as two `half` values in the bitcode clean-up.
    f16_ssa_enabled, with_f16_ssa, F16_SSA_OVR, "LARP_F16_SSA", false
);

/// Whether exact native SM 6.2 `half` arithmetic may stand for the console's 16-bit float
/// operations: `LARP_NATIVE_F16` on and a host with native 16-bit operations. Strictly gated on
/// the host's capability: without it (or switched off) every 16-bit float operation keeps the
/// exact f32 lowering with its narrowing (`f16native`). The programs whose float semantics are
/// pinned (`SOUND_LEGACY_MULS`, `FINITE_BLOOM`, `DECAL_FINITE_MATH`) never change through it: it
/// concerns 16-bit operations only, never a legacy multiply or a finite-math guard.
pub fn native_f16() -> bool {
    if !host_native_16bit() {
        return false;
    }
    if let Some(mode) = by_hash::current_tune().and_then(|tv| tv.native_f16) {
        return match mode {
            by_hash::tune_table::NativeF16Mode::Off => false,
            by_hash::tune_table::NativeF16Mode::Basic6 | by_hash::tune_table::NativeF16Mode::ExpandedFma => {
                native_f16_requested()
            }
        };
    }
    native_f16_requested()
}

/// Whether the expanded native `half` forms are asked for (`LARP_E3_NATIVE_F16_EXT`).
pub fn native_f16_ext_on() -> bool {
    if let Some(mode) = by_hash::current_tune().and_then(|tv| tv.native_f16) {
        return match mode {
            by_hash::tune_table::NativeF16Mode::ExpandedFma => e3_native_f16_ext_enabled(),
            by_hash::tune_table::NativeF16Mode::Off | by_hash::tune_table::NativeF16Mode::Basic6 => false,
        };
    }
    e3_native_f16_ext_enabled()
}

/// [`native_f16`] with its expanded forms ([`native_f16_ext_on`]).
pub fn native_f16_expanded_fma() -> bool {
    native_f16() && native_f16_ext_on()
}

// --- Bitcode passes (read by `bitcode/opt.rs`) ----------------------------------------------

wave4_switch!(
    /// `LARP_SHADER_SINK_LCA` (default on): sinking of values (and constant-row CBV loads) to
    /// the least common ancestor of their uses.
    sink_lca, with_sink_lca, SINK_LCA_OVR, "LARP_SHADER_SINK_LCA", true
);

/// [`sink_lca`] by its switch's name.
pub fn shader_sink_lca() -> bool {
    sink_lca()
}

wave4_switch!(
    /// `LARP_E3_DEMAND_SINK` (default off): loads only the loop exits use sunk out of the loop.
    e3_demand_sink_enabled, with_e3_demand_sink, E3_DEMAND_SINK_OVR, "LARP_E3_DEMAND_SINK", false
);

/// [`e3_demand_sink_enabled`] by its switch's name.
pub fn e3_demand_sink() -> bool {
    e3_demand_sink_enabled()
}

/// Whether loads only loop exits use are sunk there ([`e3_demand_sink_enabled`]).
pub fn demand_sink_exit_loads_on() -> bool {
    e3_demand_sink_enabled()
}

wave4_switch!(
    /// `LARP_W32_PRESSURE_HOIST` (default on): wave32 register-pressure aware hoisting.
    w32_pressure_hoist_enabled, with_w32_pressure_hoist, W32_PRESSURE_HOIST_OVR, "LARP_W32_PRESSURE_HOIST", true
);

/// [`w32_pressure_hoist_enabled`] by its switch's name.
pub fn w32_pressure_hoist() -> bool {
    w32_pressure_hoist_enabled()
}

wave4_switch!(
    /// `LARP_W32_PRESSURE_V2` (default on): the second register-pressure model.
    w32_pressure_v2_enabled, with_w32_pressure_v2, W32_PRESSURE_V2_OVR, "LARP_W32_PRESSURE_V2", true
);

/// [`w32_pressure_v2_enabled`] by its switch's name.
pub fn w32_pressure_v2() -> bool {
    w32_pressure_v2_enabled()
}

wave4_switch!(
    /// `LARP_E3_FMAD_CONTRACT` (default on): `FMad` contraction proven by the exponent-interval
    /// lattice. It never applies to a program whose legacy multiplies are kept sound.
    e3_fmad_contract_enabled, with_e3_fmad_contract, E3_FMAD_CONTRACT_OVR, "LARP_E3_FMAD_CONTRACT", true
);

/// [`e3_fmad_contract_enabled`] by its switch's name.
pub fn e3_fmad_contract() -> bool {
    e3_fmad_contract_enabled()
}

wave4_switch!(
    /// `LARP_E3_MESH_FOLD_DYN` (default on): the mesh fold with dynamic trip counts.
    e3_mesh_fold_dyn_enabled, with_e3_mesh_fold_dyn, E3_MESH_FOLD_DYN_OVR, "LARP_E3_MESH_FOLD_DYN", true
);

/// [`e3_mesh_fold_dyn_enabled`] by its switch's name.
pub fn e3_mesh_fold_dyn() -> bool {
    e3_mesh_fold_dyn_enabled()
}

/// Whether the mesh fold takes dynamic trip counts ([`e3_mesh_fold_dyn_enabled`]).
pub fn mesh_fold_dyn() -> bool {
    e3_mesh_fold_dyn_enabled()
}

wave4_switch!(
    /// `LARP_BITCODE_PASSES` (default on): the Wave 4 bitcode pass pipeline as a whole.
    bitcode_passes_requested, with_bitcode_passes, BITCODE_PASSES_OVR, "LARP_BITCODE_PASSES", true
);

/// Whether the Wave 4 bitcode passes run (`LARP_BITCODE_PASSES`).
pub fn bitcode_passes_enabled() -> bool {
    bitcode_passes_requested()
}

/// `LARP_LICM_CBUF`: the level of loop-invariant motion of constant-buffer loads (0 off,
/// default 1; a number).
pub fn licm_cbuf_level() -> u32 {
    static LEVEL: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *LEVEL.get_or_init(|| licm_cbuf_from(std::env::var("LARP_LICM_CBUF").ok().as_deref()))
}

/// [`licm_cbuf_level`] of a raw value: a number, `0`/`off` for none, else 1.
fn licm_cbuf_from(raw: Option<&str>) -> u32 {
    match raw.map(str::trim) {
        None => 1,
        Some(v) => v.parse().ok().unwrap_or_else(|| u32::from(wave4_switch_or(Some(v), true))),
    }
}

/// Whether constant-buffer loads move out of loops ([`licm_cbuf_level`] above 0).
pub fn licm_cbuf() -> bool {
    licm_cbuf_level() > 0
}

/// An NVIDIA wave32 experiment (opt-in `1`/`on`/`true`), only where it applies: native NVIDIA
/// wave32 translations. The host checks stay outside the read-once value, since a process can
/// translate for both widths.
fn w4_requested(cell: &'static std::sync::OnceLock<bool>, key: &str) -> bool {
    host_nvidia()
        && host_uses_wave32()
        && *cell.get_or_init(|| wave4_switch_value(std::env::var(key).ok().as_deref()) == Some(true))
}

/// `LARP_MESH_GUARD_MERGE` (opt-in, NVIDIA wave32 only): merges the mesh output guards.
pub fn mesh_guard_merge() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    w4_requested(&ON, "LARP_MESH_GUARD_MERGE")
}

static HOST_BLACKWELL: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Records whether the host is an NVIDIA Blackwell; an unknown adapter must not opt into
/// architecture-specific scheduling.
pub fn set_host_blackwell(available: bool) {
    HOST_BLACKWELL.store(available, std::sync::atomic::Ordering::Relaxed);
}

/// Whether the host is an NVIDIA Blackwell ([`set_host_blackwell`]).
pub fn host_blackwell() -> bool {
    HOST_BLACKWELL.load(std::sync::atomic::Ordering::Relaxed)
}

/// `LARP_W4_CLIFF` (opt-in): the Blackwell scheduling cliff avoidance, only on a Blackwell
/// running native NVIDIA wave32, and not with the wave32 CBV rematerialisation
/// (`LARP_W32_CBV_REMAT`, on unless off here) or the demand sink explicitly off.
pub fn w4_cliff() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    w4_requested(&ON, "LARP_W4_CLIFF")
        && host_blackwell()
        && !lower::env_switch_on("LARP_W32_CBV_REMAT")
        && wave4_switch_value(std::env::var("LARP_E3_DEMAND_SINK").ok().as_deref()) != Some(false)
}

// --- Wave 5: the NVIDIA wave32 W4 experiments and the E3 load/view-id levers ----------------
//
// larp-more-better v0.6.3 (GPL-3.0-or-later) `w4_switch!` and its E3 switches. The W4 ones only
// apply to native NVIDIA wave32 translations (Ada as well as Blackwell): opt-in `1`/`on`/
// `true`, and a tune table entry's `byte_loop`/`early_counts` decides for its programs
// (`by_hash::tune_table`, "absent fields inherit the W4 switches"), on such a host only.

/// A W4 experiment as the tune table's field `pick` says for the current program, else as its
/// switch `key` does ([`w4_requested`]); never off NVIDIA wave32.
fn w4_tuned(
    cell: &'static std::sync::OnceLock<bool>,
    key: &str,
    pick: fn(&by_hash::tune_table::ShaderTuneVec) -> Option<bool>,
) -> bool {
    w4_tuned_for(host_nvidia() && host_uses_wave32(), || by_hash::current_tune().and_then(|tv| pick(&tv)), || {
        w4_requested(cell, key)
    })
}

/// [`w4_tuned`] on a host that is (`nvidia_wave32`) or is not native NVIDIA wave32, with the
/// tune table's field (`tune`) and the switch (`asked`).
fn w4_tuned_for(nvidia_wave32: bool, tune: impl FnOnce() -> Option<bool>, asked: impl FnOnce() -> bool) -> bool {
    nvidia_wave32 && tune().unwrap_or_else(asked)
}

/// `LARP_W4_BYTE_LOOP` (opt-in, NVIDIA wave32 only; the tune table's `byte_loop` for its
/// programs): the byte loop's bounded latch in the bitcode loop passes. Its pass reads it once
/// it is wired into this translator's pipeline (`bitcode/opt/bounded_loops.rs`).
#[allow(dead_code)] // the bitcode pass is outside the emit/ files this switch is set in
pub(crate) fn w4_byte_loop() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    w4_tuned(&ON, "LARP_W4_BYTE_LOOP", |tv| tv.byte_loop)
}

/// `LARP_W4_EARLY_COUNTS` (opt-in, NVIDIA wave32 only; the tune table's `early_counts` for its
/// programs): mesh output counts set before the vertex and primitive loops.
#[allow(dead_code)] // the bitcode pass is outside the emit/ files this switch is set in
pub(crate) fn w4_early_counts() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    w4_tuned(&ON, "LARP_W4_EARLY_COUNTS", |tv| tv.early_counts)
}

/// `LARP_W4_TABLE_SPAN` (opt-in, NVIDIA wave32 only): consecutive dwords of a descriptor
/// table's slot lists read as one vector load (`bitcode::load_vec`'s `join_table_words`), in
/// `Shader::finish` before the clean-up, unless the tune table's `load_vec_span` is 0.
pub(crate) fn w4_table_span() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    w4_requested(&ON, "LARP_W4_TABLE_SPAN")
}

wave4_switch!(
    /// `LARP_E3_LOAD_VEC_WIDE` (default off; opt-in): wide raw-load vectorisation (shifted and
    /// clamped offsets, splits up to 4095 bytes).
    e3_load_vec_wide_enabled, with_e3_load_vec_wide, E3_LOAD_VEC_WIDE_OVR, "LARP_E3_LOAD_VEC_WIDE", false
);

/// [`e3_load_vec_wide_enabled`] for this crate's passes. `bitcode::load_vec` holds v0.6.3's
/// wide rules already, under its own register budget; this is the switch's reading for the
/// pass that grows past them.
#[allow(dead_code)] // no pass in the emit/ files this switch is set in reads it yet
pub(crate) fn e3_load_vec_wide() -> bool {
    e3_load_vec_wide_enabled()
}

wave4_switch!(
    /// `LARP_E3_UNIFORM_VIEWID` (default off; opt-in): the uniform-register (`UR`) expansion of
    /// host table loads and an exact `dx.viewIdState`.
    e3_uniform_viewid_enabled, with_e3_uniform_viewid, E3_UNIFORM_VIEWID_OVR, "LARP_E3_UNIFORM_VIEWID", false
);

/// [`e3_uniform_viewid_enabled`] for this crate's passes. The exact view-id dependence table
/// needs the bitcode dependence pass (`Module::exact_view_id_state` in v0.6.3), which this
/// translator has not got: `Shader::finish` keeps declaring every output dependent on every
/// input, which is always right.
#[allow(dead_code)] // the dependence pass is not ported (`bitcode/`)
pub(crate) fn e3_uniform_viewid() -> bool {
    e3_uniform_viewid_enabled()
}

// --- NVIDIA uniform datapath (ULDC) -----------------------------------------------------------

wave4_switch!(
    /// `LARP_PROMO_CBV_ULDC` (default on): a table constant buffer the program reads at fixed
    /// places of its table becomes a root CBV (`PROMOTED_CBV_BASE` up in [`ROOT_CBV_SPACE`]),
    /// whose uniform loads NVIDIA serves from its uniform datapath (`ULDC` into `UR` registers,
    /// the L0 constant cache) instead of L1TEX. Under the root-signature budget
    /// ([`stage_root_cap`], [`root_budget_guard`]); off: no table CBV is promoted.
    promo_cbv_uldc_enabled, with_promo_cbv_uldc, PROMO_CBV_ULDC_OVR, "LARP_PROMO_CBV_ULDC", true
);

wave4_switch!(
    /// `LARP_GFX_ULDC_S3` (default on): the graphics stages (pixel, vertex, mesh) take part in
    /// the ULDC promotions ([`promo_cbv_uldc_enabled`]); off, only compute programs do.
    e3_gfx_uldc_s3_enabled, with_e3_gfx_uldc_s3, GFX_ULDC_S3_OVR, "LARP_GFX_ULDC_S3", true
);

wave4_switch!(
    /// `LARP_FLAT_TABLE_ULDC` (default on): descriptor tables read as flat constant memory
    /// through ULDC. This translator's host binds no flat-table root CBV (`larp-gpu` declares
    /// none), so it only narrows: off, it leaves the ULDC promotions to compute programs
    /// exactly as [`e3_gfx_uldc_s3_enabled`] off does.
    flat_table_uldc_enabled, with_flat_table_uldc, FLAT_TABLE_ULDC_OVR, "LARP_FLAT_TABLE_ULDC", true
);

wave4_switch!(
    /// `LARP_GFX_STATIC_SAMPLER_ROOT` (default on): larp-more-better's dense title-sampler
    /// register ABI for graphics programs. Here every sampler whose words a program fixes is a
    /// static sampler of the root signature already (no root DWORD, [`HostShader::static_samplers`]),
    /// and a title sampler read from its table needs a register ABI `larp-gpu` does not declare;
    /// so this reports the setting for the host and changes no translation.
    gfx_static_sampler_root_enabled, with_gfx_static_sampler_root, GFX_STATIC_SAMPLER_ROOT_OVR,
    "LARP_GFX_STATIC_SAMPLER_ROOT", true
);

wave4_switch!(
    /// `LARP_NV_UNIFORM_SIZE_VIEW` (default off; opt-in): on NVIDIA, a buffer's size query
    /// shares the uniform handle of its loads (one descriptor fetch, kept uniform for ULDC)
    /// instead of taking a dedicated non-uniform handle (which only AMD's compiler needs).
    nv_uniform_size_view_enabled, with_nv_uniform_size_view, NV_UNIFORM_SIZE_VIEW_OVR,
    "LARP_NV_UNIFORM_SIZE_VIEW", false
);

// Adapted from larp-more-better v0.7.0 (862f596), GPL-3.0-or-later.
wave4_switch!(
    /// `LARP_F1_FAST_SCAN` (default on; `0`/`off` restores the 0.6.3 LDS-scratch scan): in the
    /// ray-tile sorts and their siblings (`lower::FAST_SCAN_BARRIER_HASHES` only, every other
    /// program translates as before), a wave reduction behind a loop each lane leaves on its
    /// own stays the host's wave operation, behind a group barrier in its own block that
    /// brings every lane of the wave together again (`Lower::scan_meets`), instead of going
    /// through one LDS dword per thread between two barriers (`Lower::lds_reduction`). Past a
    /// loop a lane may abort early, it goes through LDS still
    /// (`Lower::scan_through_lds_past_aborting_loops`). Fixes the black/grey squares under
    /// native DLSS and around the sun and horizon.
    f1_fast_scan_enabled, with_f1_fast_scan, F1_FAST_SCAN_OVR, "LARP_F1_FAST_SCAN", true
);

/// Whether a stage takes part in the ULDC promotions ([`promo_cbv_uldc_enabled`],
/// [`e3_gfx_uldc_s3_enabled`], [`flat_table_uldc_enabled`]).
pub fn uldc_stage_allowed(stage: HwStage) -> bool {
    match stage {
        HwStage::Cs => true,
        HwStage::Ps | HwStage::Vs | HwStage::Ms => e3_gfx_uldc_s3_enabled() && flat_table_uldc_enabled(),
        _ => false,
    }
}

/// Whether `stage` promotes table constant buffers to root CBVs for ULDC.
pub fn uldc_promo_for(stage: HwStage) -> bool {
    promo_cbv_uldc_enabled() && uldc_stage_allowed(stage)
}

/// Whether every stage of a pipeline with these stages fits the D3D12 root signature: each
/// stage within its [`stage_root_cap`] (whose caps sum to [`ROOT_SIGNATURE_DWORDS`] over a
/// vertex or mesh stage with a pixel stage) and the whole within 64 DWORDs (`over64 = 0`).
pub fn root_budget_fits(stages: &[&HostShader]) -> bool {
    let each = stages.iter().all(|s| !s.has_promotions() || s.root_dwords() <= stage_root_cap(s.stage));
    let total: u32 = stages.iter().map(|s| s.root_dwords()).sum();
    each && total <= ROOT_SIGNATURE_DWORDS
}

// --- Constant folded twins (`LARP_UBER_CONSTS_SPEC`) -----------------------------------------

pub use const_fold::{ConstAssumption, ConstAssumptions, ConstKind, translate_with_const_assumptions};

/// [`translate`] with the root constants and statically addressed table-CBV dwords of
/// `assumptions` taken as constants (`const_fold`): the specialised twin `larp-gpu`'s guarded
/// uber specialisation runs where its guard holds, and the number of reads the assumptions
/// replaced. The caller must guard every assumption when it runs the twin; a twin with no
/// replaced read is no twin ([`ConstAssumptions::specialize`] refuses it).
pub fn translate_with_consts(
    container: &[u8],
    assumptions: &ConstAssumptions,
) -> (Result<HostShader, ShaderError>, u32) {
    translate_with_const_assumptions(container, assumptions)
}

/// Whether a constant folded translation is in progress on this thread.
pub fn const_folding() -> bool {
    const_fold::active()
}

// --- Store provenance (`LARP_STORE_PROVENANCE`) ---------------------------------------------

pub use store_provenance::{StoreKind, StoreProvenance};

/// What a translated program can write, as one domain ([`HostShader::store_domain`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum StoreDomain {
    /// No UAV write and no atomic.
    None,
    /// Buffers only.
    Buffers,
    /// Images (textures) only.
    Images,
    /// Both, or a write the scan cannot place (raw memory, the fault ring).
    Mixed,
}

impl StoreProvenance {
    /// The domain of the writes this provenance allows ([`StoreDomain`]).
    pub fn domain(&self) -> StoreDomain {
        type S = StoreProvenance;
        const BUF: u16 = S::STORES_ROOT_UAV
            | S::STORES_FIXED_TABLE_BUF
            | S::STORES_ROOT_INDEXED_BUF
            | S::STORES_DYNAMIC_HEAP_BUF;
        const IMG: u16 = S::STORES_FIXED_TABLE_IMG | S::STORES_ROOT_INDEXED_IMG | S::STORES_DYNAMIC_HEAP_IMG;
        let f = self.store_flags;
        if f == 0 {
            return StoreDomain::None;
        }
        if f & (S::STORES_RAW_MEMORY_ADDR | S::STORES_FAULT_RING) != 0 {
            return StoreDomain::Mixed;
        }
        match (f & BUF != 0, f & IMG != 0) {
            (true, false) => StoreDomain::Buffers,
            (false, true) => StoreDomain::Images,
            // (atomics alone: no domain the scan could place)
            _ => StoreDomain::Mixed,
        }
    }
}

/// The store provenance of the DXIL container `dxil` ([`StoreProvenance::scan_dxil`]), kept by
/// the container's bytes so that every pipeline sharing a translation scans it once. An empty
/// container (its bytes moved out) is [`StoreProvenance::unknown`].
pub fn store_provenance_of(dxil: &[u8]) -> StoreProvenance {
    use std::sync::{Mutex, OnceLock};
    type Kept = Mutex<std::collections::HashMap<[u8; 32], StoreProvenance>>;
    static KEPT: OnceLock<Kept> = OnceLock::new();
    if dxil.is_empty() {
        return StoreProvenance::unknown();
    }
    let key = *blake3::hash(dxil).as_bytes();
    let kept = KEPT.get_or_init(Default::default);
    if let Some(p) = kept.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
        return p.clone();
    }
    let p = StoreProvenance::scan_dxil(dxil);
    let mut map = kept.lock().unwrap_or_else(|e| e.into_inner());
    if map.len() >= 1 << 16 {
        map.clear();
    }
    map.insert(key, p.clone());
    p
}

impl HostShader {
    /// What this translation can write ([`store_provenance_of`] its container): whether it only
    /// writes buffers, only images, both, or nothing, and how each store is bound. Cached by the
    /// container's bytes; no field of [`HostShader`] changes for it.
    pub fn store_provenance(&self) -> StoreProvenance {
        store_provenance_of(&self.dxil)
    }

    /// The domain of [`Self::store_provenance`].
    pub fn store_domain(&self) -> StoreDomain {
        self.store_provenance().domain()
    }
}

#[cfg(test)]
mod wave4_tests {
    use super::*;

    #[test]
    fn switch_values_read_as_the_switches_say() {
        for off in ["0", "off", " OFF ", "false", "No"] {
            assert_eq!(wave4_switch_value(Some(off)), Some(false), "{off:?}");
            assert!(!wave4_switch_or(Some(off), true));
        }
        for on in ["1", "on", "TRUE", " yes "] {
            assert_eq!(wave4_switch_value(Some(on)), Some(true), "{on:?}");
            assert!(wave4_switch_or(Some(on), false));
        }
        for other in [None, Some(""), Some("maybe")] {
            assert_eq!(wave4_switch_value(other), None);
            assert!(wave4_switch_or(other, true));
            assert!(!wave4_switch_or(other, false));
        }
    }

    #[test]
    fn native_f16_needs_the_hosts_16bit_ops() {
        // (a fresh thread for the thread overrides; the host's capability is process wide)
        std::thread::spawn(|| {
            with_native_f16(true, || {
                let host = host_native_16bit();
                assert_eq!(native_f16(), host);
                with_e3_native_f16_ext(false, || assert!(!native_f16_expanded_fma()));
                with_e3_native_f16_ext(true, || assert_eq!(native_f16_expanded_fma(), host));
            });
            with_native_f16(false, || {
                assert!(!native_f16());
                assert!(!native_f16_expanded_fma());
            });
        })
        .join()
        .unwrap();
    }

    #[test]
    fn overrides_restore_and_stay_on_their_thread() {
        std::thread::spawn(|| {
            let before = [f16_ssa_enabled(), sink_lca(), promo_cbv_uldc_enabled(), nv_uniform_size_view_enabled()];
            with_f16_ssa(!before[0], || {
                assert_eq!(f16_ssa_enabled(), !before[0]);
                with_sink_lca(!before[1], || assert_eq!(shader_sink_lca(), !before[1]));
                with_promo_cbv_uldc(false, || assert!(!uldc_promo_for(HwStage::Cs)));
                with_nv_uniform_size_view(true, || assert!(nv_uniform_size_view_enabled()));
            });
            let after = [f16_ssa_enabled(), sink_lca(), promo_cbv_uldc_enabled(), nv_uniform_size_view_enabled()];
            assert_eq!(before, after);
        })
        .join()
        .unwrap();
    }

    #[test]
    fn graphics_uldc_follows_its_switches_and_compute_always_may() {
        std::thread::spawn(|| {
            with_promo_cbv_uldc(true, || {
                with_e3_gfx_uldc_s3(true, || {
                    with_flat_table_uldc(true, || {
                        for stage in [HwStage::Cs, HwStage::Ps, HwStage::Vs, HwStage::Ms] {
                            assert!(uldc_promo_for(stage), "{stage:?}");
                        }
                    });
                    with_flat_table_uldc(false, || {
                        assert!(uldc_promo_for(HwStage::Cs));
                        assert!(!uldc_promo_for(HwStage::Ps));
                    });
                });
                with_e3_gfx_uldc_s3(false, || {
                    assert!(uldc_promo_for(HwStage::Cs));
                    for stage in [HwStage::Ps, HwStage::Vs, HwStage::Ms] {
                        assert!(!uldc_promo_for(stage), "{stage:?}");
                    }
                });
            });
        })
        .join()
        .unwrap();
    }

    #[test]
    fn w4_experiments_apply_on_nvidia_wave32_alone_and_the_tune_table_decides_for_its_programs() {
        let never = || -> bool { panic!("the switch is not asked off NVIDIA wave32 or with a tune entry") };
        for (tune, asked) in [(None, false), (None, true), (Some(false), true), (Some(true), false)] {
            assert!(!w4_tuned_for(false, || tune, || asked), "{tune:?} {asked}");
        }
        assert!(w4_tuned_for(true, || None, || true));
        assert!(!w4_tuned_for(true, || None, || false));
        assert!(w4_tuned_for(true, || Some(true), never));
        assert!(!w4_tuned_for(true, || Some(false), never));
        if !(host_nvidia() && host_uses_wave32()) {
            assert!(!w4_byte_loop() && !w4_early_counts() && !w4_table_span());
        }
    }

    #[test]
    fn e3_load_vec_wide_and_uniform_viewid_are_opt_in_and_override_per_thread() {
        std::thread::spawn(|| {
            let before = [e3_load_vec_wide(), e3_uniform_viewid()];
            with_e3_load_vec_wide(true, || {
                assert!(e3_load_vec_wide());
                with_e3_uniform_viewid(true, || assert!(e3_uniform_viewid()));
                with_e3_uniform_viewid(false, || assert!(!e3_uniform_viewid()));
            });
            with_e3_load_vec_wide(false, || assert!(!e3_load_vec_wide()));
            assert_eq!(before, [e3_load_vec_wide(), e3_uniform_viewid()]);
            if std::env::var_os("LARP_E3_LOAD_VEC_WIDE").is_none() {
                assert!(!before[0], "default off");
            }
            if std::env::var_os("LARP_E3_UNIFORM_VIEWID").is_none() {
                assert!(!before[1], "default off");
            }
        })
        .join()
        .unwrap();
    }

    #[test]
    fn rr_rt_blend_is_exported_for_the_host() {
        assert_eq!(parse_rr_rt_blend(Some("raw")), Some(0.0));
        assert_eq!(rr_rt_blend_for(Some(0.5), false), None);
        assert!(rr_rt_blend_excluded_hashes_for(None).is_empty());
        assert_eq!(RT_OPAQUE_TEMPORAL_RESOLVE, 0x7188_3e40_620a_567a);
        // unlatched here: no translation takes the blend
        assert!(!rr_shader_gate() || rr_rt_blend_excluded_hashes().len() <= 1);
        let _ = (RT_OPAQUE_SPATIAL_FILTER, RT_OPAQUE_SPATIAL_FILTER_STD, latch_rr_shader_gate as fn(bool) -> bool);
    }

    #[test]
    fn licm_levels() {
        assert_eq!(licm_cbuf_from(None), 1);
        assert_eq!(licm_cbuf_from(Some("0")), 0);
        assert_eq!(licm_cbuf_from(Some("off")), 0);
        assert_eq!(licm_cbuf_from(Some("2")), 2);
        assert_eq!(licm_cbuf_from(Some("on")), 1);
    }

    #[test]
    fn the_stage_caps_keep_every_pipeline_within_64_dwords() {
        assert_eq!(stage_root_cap(HwStage::Ps) + stage_root_cap(HwStage::Vs), ROOT_SIGNATURE_DWORDS);
        assert_eq!(stage_root_cap(HwStage::Ps) + stage_root_cap(HwStage::Ms), ROOT_SIGNATURE_DWORDS);
        assert!(stage_root_cap(HwStage::Cs) <= ROOT_SIGNATURE_DWORDS);
    }

    #[test]
    fn store_domains() {
        type S = StoreProvenance;
        let with = |flags: u16| S { store_flags: flags, ..S::no_stores() };
        assert_eq!(S::no_stores().domain(), StoreDomain::None);
        assert_eq!(with(S::STORES_DYNAMIC_HEAP_BUF | S::STORES_ROOT_UAV).domain(), StoreDomain::Buffers);
        assert_eq!(with(S::STORES_FIXED_TABLE_IMG).domain(), StoreDomain::Images);
        assert_eq!(with(S::STORES_FIXED_TABLE_IMG | S::STORES_FIXED_TABLE_BUF).domain(), StoreDomain::Mixed);
        assert_eq!(with(S::STORES_DYNAMIC_HEAP_BUF | S::STORES_RAW_MEMORY_ADDR).domain(), StoreDomain::Mixed);
        assert_eq!(S::unknown().domain(), StoreDomain::Mixed);
        assert_eq!(with(S::HAS_ATOMICS).domain(), StoreDomain::Mixed);
        // (an empty container: unknown, and nothing kept)
        assert_eq!(store_provenance_of(&[]), S::unknown());
        // (bytes that are no container: unknown, kept for the next look)
        assert_eq!(store_provenance_of(b"not a container"), S::unknown());
        assert_eq!(store_provenance_of(b"not a container"), S::unknown());
    }
}

#[cfg(test)]
mod kills_go_on_tests {
    use super::{KillsGoOn, kills_go_on_default_for, kills_go_on_key_of, kills_go_on_takes, rdna2_device, read_kills_go_on};

    const A: u64 = 0xc10e_7d95_d826_6d2a;
    const B: u64 = 0x43fc_2af1_f709_20f1;

    #[test]
    fn rdna_exclusions_only_change_the_five_programs_on_an_enabled_amd_host() {
        let (policy, unread) = read_kills_go_on(Some(" RDNA-exclusions "));
        assert!(unread.is_empty());
        assert_eq!(policy, KillsGoOn::RdnaExclusions);
        for hash in super::RDNA_DISCARD_PROGRAMS {
            assert!(kills_go_on_takes(&KillsGoOn::ByHost, true, true, hash));
            assert!(!kills_go_on_takes(&policy, true, true, hash));
            assert!(kills_go_on_takes(&KillsGoOn::All, true, true, hash));
            assert!(kills_go_on_takes(&KillsGoOn::Named(vec![hash]), true, true, hash));
        }
        let other = A + 1;
        assert!(kills_go_on_takes(&policy, true, true, other));
        assert!(!kills_go_on_takes(&policy, true, false, other));
        assert!(!kills_go_on_takes(&policy, false, true, other));
        assert_eq!(kills_go_on_key_of(true, &policy, true, true).as_deref(), Some("rdna-exclusions"));
        assert_eq!(kills_go_on_key_of(false, &policy, true, true), None);
        assert_eq!(kills_go_on_key_of(true, &policy, false, true), None);
        assert_eq!(kills_go_on_key_of(true, &policy, true, false), None);
    }

    /// `LARP_KILLS_GO_ON` unset takes every program on an AMD host (but an RX 6000 one), and
    /// the cache keys `all` there. `0` and its other words take none and are in no key, so a
    /// run with them is translated as before the form. A list takes the programs it names.
    #[test]
    fn kills_go_on_is_an_amd_hosts_default_and_zero_turns_it_off() {
        for unset in [None, Some(""), Some("  ")] {
            let (asked, unread) = read_kills_go_on(unset);
            assert_eq!(asked, KillsGoOn::ByHost, "{unset:?}");
            assert!(unread.is_empty(), "{unset:?}");
            assert!(kills_go_on_takes(&asked, true, true, A) && kills_go_on_takes(&asked, true, true, B), "{unset:?}");
            assert_eq!(asked.key(true).as_deref(), Some("all"), "{unset:?}");
        }
        for off in ["0", "off", " NONE ", "false", "no"] {
            let (asked, unread) = read_kills_go_on(Some(off));
            assert_eq!(asked, KillsGoOn::None, "{off:?}");
            assert!(unread.is_empty(), "{off:?}");
            for (host, default) in [(false, false), (true, false), (true, true)] {
                assert!(
                    !kills_go_on_takes(&asked, host, default, A) && !kills_go_on_takes(&asked, host, default, B),
                    "{off:?} host={host} default={default}"
                );
                assert_eq!(asked.key(default), None, "{off:?} default={default}");
            }
        }
        let (asked, _) = read_kills_go_on(Some("0xC10E7D95D8266D2A"));
        assert_eq!(asked, KillsGoOn::Named(vec![A]));
        assert!(kills_go_on_takes(&asked, true, true, A) && !kills_go_on_takes(&asked, true, true, B));
        let (asked, _) = read_kills_go_on(Some(" C10E7D95D8266D2A , 0x43fc2af1f70920f1,c10e7d95d8266d2a,"));
        assert_eq!(asked, KillsGoOn::Named(vec![B, A]));
        for all in ["1", "on", "All", " YES ", "all,c10e7d95d8266d2a", "yes,0x43fc2af1f70920f1"] {
            assert_eq!(read_kills_go_on(Some(all)).0, KillsGoOn::All, "{all:?}");
        }
    }

    /// `LARP_KILLS_GO_ON` picks among the programs `LARP_NO_LIVE_QUADS` takes. Where that takes
    /// none (`LARP_NO_LIVE_QUADS=0`) no translation changes with it, so the cache's key has
    /// nothing of it, unset or set: setting it there translates no shader again. Where
    /// `LARP_NO_LIVE_QUADS` is on, the key is the switch as read.
    #[test]
    fn kills_go_on_is_in_no_key_where_no_live_quads_takes_no_program() {
        let read = |value: Option<&str>| read_kills_go_on(value).0;
        let key = |no_live: bool, value: Option<&str>, host: bool| kills_go_on_key_of(no_live, &read(value), host, host);
        for value in [None, Some("all"), Some("0"), Some("c10e7d95d8266d2a"), Some("of")] {
            assert_eq!(key(false, value, true), None, "{value:?}");
        }
        assert_eq!(key(true, None, true).as_deref(), Some("all"));
        assert_eq!(key(true, Some("all"), true).as_deref(), Some("all"));
        assert_eq!(key(true, Some("0"), true), None);
        let list = key(true, Some("c10e7d95d8266d2a,0x43FC2AF1F70920F1"), true);
        assert_eq!(list.as_deref(), Some("43fc2af1f70920f1,c10e7d95d8266d2a"));
        for value in [None, Some("all"), Some("c10e7d95d8266d2a")] {
            assert_eq!(key(true, value, false), None, "{value:?}");
        }
    }

    /// On an RX 6000 card (RDNA 2) the form is not confirmed: unset takes no program there and
    /// the cache's key has nothing of it, so the translations are the ones from before the form.
    /// Asked for there (`all`, a list), it is taken as on another AMD card.
    #[test]
    fn kills_go_on_is_off_on_rdna2_unless_asked_for() {
        let read = |value: Option<&str>| read_kills_go_on(value).0;
        assert!(kills_go_on_default_for(true, false));
        assert!(!kills_go_on_default_for(true, true));
        assert!(!kills_go_on_default_for(false, false) && !kills_go_on_default_for(false, true));
        let default = kills_go_on_default_for(true, true);
        let key = |value: Option<&str>| kills_go_on_key_of(true, &read(value), true, default);
        for value in [None, Some(""), Some("0"), Some("of")] {
            assert_eq!(key(value), None, "{value:?}");
            assert!(!kills_go_on_takes(&read(value), true, default, A), "{value:?}");
        }
        assert_eq!(key(Some("all")).as_deref(), Some("all"));
        assert_eq!(key(Some("1")).as_deref(), Some("all"));
        assert_eq!(key(Some("c10e7d95d8266d2a")).as_deref(), Some("c10e7d95d8266d2a"));
        // What the key says is what is taken.
        for (value, takes) in [(None, false), (Some("0"), false), (Some("all"), true), (Some("c10e7d95d8266d2a"), true)] {
            assert_eq!(kills_go_on_takes(&read(value), true, default, A), takes, "{value:?}");
            assert_eq!(key(value).is_some(), takes, "{value:?}");
        }
        assert!(!kills_go_on_takes(&read(Some("c10e7d95d8266d2a")), true, default, B));
    }

    /// `LARP_KILLS_GO_ON` is for an AMD card: on another host it takes no program, unset and
    /// `all` included, so the translations of that host are the ones it has without the form.
    #[test]
    fn kills_go_on_takes_programs_on_an_amd_host_only() {
        for value in [None, Some("all"), Some("1"), Some("c10e7d95d8266d2a"), Some("all,c10e7d95d8266d2a")] {
            let (asked, _) = read_kills_go_on(value);
            assert!(kills_go_on_takes(&asked, true, true, A), "{value:?}");
            for default in [false, true] {
                assert!(
                    !kills_go_on_takes(&asked, false, default, A) && !kills_go_on_takes(&asked, false, default, B),
                    "{value:?}"
                );
            }
        }
    }

    /// A value of `LARP_KILLS_GO_ON` with an entry that is no hash (a mistyped `off` too) is
    /// read as unset, so an AMD host keeps its default, and the entry is named as written for
    /// the log: the mistake is not passed over in silence.
    #[test]
    fn kills_go_on_names_the_entries_it_did_not_read() {
        for (value, entry) in [("of", "of"), ("c10e7d95d8266d2a, XYZ", "XYZ"), ("c10e7d95", "c10e7d95")] {
            let (asked, unread) = read_kills_go_on(Some(value));
            assert_eq!(asked, KillsGoOn::ByHost, "{value:?}");
            assert_eq!(unread, [entry], "{value:?}");
            assert!(kills_go_on_takes(&asked, true, true, A) && !kills_go_on_takes(&asked, false, true, A), "{value:?}");
        }
        let (asked, unread) = read_kills_go_on(Some("all,Junk"));
        assert_eq!(asked, KillsGoOn::All);
        assert_eq!(unread, ["Junk"]);
    }

    /// RX 6000 cards by their device ids, and the cards beside them that are not.
    #[test]
    fn rdna2_cards_are_told_by_device_id() {
        // RX 6950 XT, 6900 XT, 6800 (Navi 21); 6700 XT (Navi 22); 6600 XT, 6600 (Navi 23);
        // 6500 XT, 6400 (Navi 24); the ends of the ranges.
        for rdna2 in [0x73A5, 0x73BF, 0x73AB, 0x73DF, 0x73FF, 0x73EF, 0x743F, 0x7422, 0x73A0, 0x7420] {
            assert!(rdna2_device(rdna2), "{rdna2:#06x}");
        }
        // RX 5700 XT (RDNA 1), 7900 XTX, 7800 XT, 7600 (RDNA 3), 9070 XT (RDNA 4), Raphael's
        // graphics; the ids just outside the ranges.
        for other in [0x731F, 0x744C, 0x747E, 0x7480, 0x73F0, 0x7550, 0x164E, 0x739F, 0x7400, 0x741F, 0x7440] {
            assert!(!rdna2_device(other), "{other:#06x}");
        }
    }
}

#[cfg(test)]
mod paired_retry_tests {
    use super::*;

    /// A minimal translated program: what these decisions weigh is which result the program
    /// carries, not what it holds.
    fn host_shader() -> HostShader {
        HostShader {
            stage: HwStage::Cs,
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
        }
    }

    /// What the lane-pair capture keeps: a refusal naming a descriptor read only as data
    /// ([`lower::ONLY_DATA`]) -- the one refusal [`emit`] retries with
    /// [`lower::with_measured_descriptors`] -- at the place it was refused at. Every other
    /// refusal names nothing that retry acts on, and a success refuses nothing, so neither
    /// is kept.
    #[test]
    fn lane_pair_capture_keeps_only_data_at_its_place() {
        let data_refused = Err(ShaderError::Unsupported {
            offset: 0x2F,
            what: lower::ONLY_DATA,
        });
        assert_eq!(
            lane_pair_data_refusal(&data_refused),
            Some((0x2F, lower::ONLY_DATA)),
            "the data refusal is kept, at the place it was refused at",
        );
        // Another refusal names nothing the retry acts on.
        let other_refused = Err(ShaderError::Unsupported {
            offset: 0x18,
            what: lower::MASK_ELSEWHERE,
        });
        assert_eq!(
            lane_pair_data_refusal(&other_refused),
            None,
            "a refusal naming anything else is not kept",
        );
        // A success refuses nothing.
        let done = Ok((host_shader(), Some(32)));
        assert_eq!(lane_pair_data_refusal(&done), None, "a success refuses nothing");
    }

    /// The final form's own refusal, for the [`settled`] tests.
    fn own_refusal() -> Result<HostShader, ShaderError> {
        Err(ShaderError::Unsupported {
            offset: 0x18,
            what: lower::MASK_ELSEWHERE,
        })
    }

    /// The final result with the lane-pair refusal preferred: the [`lower::ONLY_DATA`]
    /// refusal stands in for the final form's own refusal -- [`emit`] retries it
    /// alone, and `MEASURED` is set only there -- at the place the lane-pair form was
    /// refused at. Everything else stands as it is.
    #[test]
    fn settled_prefers_the_lane_pair_data_refusal() {
        let paired = Some((0x2F, lower::ONLY_DATA));
        // The retry acts on the lane-pair refusal, so it is the one that stands.
        assert_eq!(
            settled(own_refusal(), paired),
            Err(ShaderError::Unsupported {
                offset: 0x2F,
                what: lower::ONLY_DATA,
            }),
            "the lane-pair data refusal stands, at its own place",
        );
        // With no lane-pair refusal, the final form's own refusal stands as it is.
        assert_eq!(
            settled(own_refusal(), None),
            own_refusal(),
            "with nothing to prefer, the final form's refusal stands",
        );
        // A success is never stood in for.
        assert_eq!(settled(Ok(host_shader()), paired), Ok(host_shader()), "a success stands");
        // The retry acts on an `Unsupported` refusal alone: any other result stands as it is.
        assert_eq!(
            settled::<HostShader>(
                Err(ShaderError::Isa {
                    offset: 0x4,
                    reason: "bad isa",
                }),
                paired,
            ),
            Err(ShaderError::Isa {
                offset: 0x4,
                reason: "bad isa",
            }),
            "a refusal that is not `Unsupported` stands",
        );
    }
    #[test]
    fn emit_forms_preserves_only_data_refusal_for_measured_retry() {
        let paired = Some(Err(ShaderError::Unsupported {
            offset: 0x2F,
            what: lower::ONLY_DATA,
        }));
        assert_eq!(
            paired_or_refused(Ok(host_shader()), paired, 0x1234, true),
            Err(ShaderError::Unsupported {
                offset: 0x2F,
                what: lower::ONLY_DATA,
            }),
            "emit_forms must preserve the paired form data-only refusal for the measured retry",
        );
    }

    #[test]
    fn emit_forms_keeps_wave64_fallback_when_lane_pair_data_is_refused() {
        let paired = Some(Err(ShaderError::Unsupported {
            offset: 0x2F,
            what: lower::ONLY_DATA,
        }));
        let result = paired_or_refused(Ok(host_shader()), paired, 0x1234, false);
        assert!(matches!(result, Ok(shader) if shader.stage == HwStage::Cs));
    }
}
