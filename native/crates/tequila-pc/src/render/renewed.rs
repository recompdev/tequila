//! Darner cd1ef4b, 637c992 and f45d664 (GPL-3.0-or-later).
//! Programs of ours that were put right after packs with them were made.
//!
//! A pack is made once on the player's PC, which takes minutes, and has our own programs (`shaders/replace`) as they were then. A newer one of these
//! runs in the place of the pack's without a new pack: it binds what the pack's own binds ([`declared`]), so the pack's binding data holds for it.
//! Where the pack's code declares anything else, the pack's runs. Tequila keeps the original shader sources unchanged.
//!
//! What was put right:
//! * the sorting of tiles for projected decals, translated: with waves of 32 a tile of two objects, one in its upper and one in its lower half,
//!   was taken for one, and whole squares of 8 by 8 pixels lost their stains. Ours; its source is beside it in `shaders/programs`;
//! * what the frames before leave of the light from other surfaces: on shelves, caps and all else that is small, and wherever the view moves, it was
//!   forgotten after a frame or two, and soft spots of shadow or light came and went there, most of all with DLSS and Ray Reconstruction. From Beer 0.15.6
//!   (Beer-XOF, GPL-3.0-or-later), with rules against light that stays behind vehicles from Fidelity (808squigg, GPL-3.0-or-later) and of our own;
//!   the source says what was changed. `steady_indirect_light` in F10 and the launcher, or `LARP_STEADY_INDIRECT_LIGHT=1` (off by default), enables it instead of the pack's own.
//!   It keeps one round of the probes' rays (32 frames), and a thin edge keeps its light though the upscaler shifts the picture.
//!   With Steady Indirect Light on, `LARP_STEADY_LEAVES=1` (off by default) runs the build in which leaves and whatever else sways keep a few frames too.
//!   Which of two builds is the faster one is a matter of the card ([`straight`]).
//!
//! Darner has seven more here: the five shadows of local lights (VODKA #2460) and their two filters (VODKA #4057). Tequila's packs have those
//! already, in versions of its own that are faster, so they stay out.
//!
//! It is made with `dxc -T cs_6_6 -E main -HV 2021 -O3 -Qstrip_reflect -Qstrip_debug shaders/programs/<hash>.compute.hlsl`,
//! the second with `-Gis` too, as Beer makes it. Its two other builds have `-D SHORT_HISTORY=1` (`_short`) and `-D STEADY_LEAVES=1` (`_leaves`).
use std::sync::OnceLock;

use super::desc::Stage;

pub(super) mod leaves;
pub(super) mod normals;

/// What the frames before leave of the light from other surfaces.
const LIGHT: u64 = 0x34fb_51b8_a031_2e82;

// On RX 6800 a negative bent cone tilt can become positive and occlude
// a flat floor at grazing angles. Reported and tested by zadyma.
// Rebuild with shaders/programs/build_bent_cones.py.
const BENT_CONES: u64 = 0x1171_43a2_78e9_a631;
static SIGNED_CONES: &[u8] = include_bytes!("../../shaders/programs/117143a278e9a631.dxil");

/// `LARP_RDNA2_BENT_CONES=0`: the pack's own runs, to compare.
fn use_signed_cones() -> bool {
    super::card::shadow_gpu() && super::light::rays() && super::dlss_inputs::says("LARP_RDNA2_BENT_CONES")
}

static LIGHT_STEADY: &[u8] = include_bytes!("../../shaders/programs/34fb51b8a0312e82.dxil");
/// Short-history build of [`LIGHT`] carrying `probe_weights` (Darner #1161 / Fidelity `cb003eb0`),
/// used when Max Ray Tracing is on and `LARP_STEADY_INDIRECT_LIGHT` is off.
static LIGHT_SHORT: &[u8] = include_bytes!("../../shaders/programs/34fb51b8a0312e82_short.dxil");
/// [`LIGHT_STEADY`] built with `STEADY_LEAVES`: what sways keeps at least the floor's frames, is looked for around and averaged, and is still not held.
static LIGHT_LEAVES: &[u8] = include_bytes!("../../shaders/programs/34fb51b8a0312e82_leaves.dxil");

/// [`LIGHT_STEADY`] built with `GLOSS_STRAIGHT`: the same light from the same pixels, the near ones read four at a time and not one by one.
static LIGHT_STRAIGHT: &[u8] = include_bytes!("../../shaders/programs/34fb51b8a0312e82_straight.dxil");

/// Compute programs by hash, each in the forms a pack may have it in.
static RENEWED: [(u64, &[&[u8]]); 2] = [
    (0x0e90_505e_ff27_4aa4, &[include_bytes!("../../shaders/programs/0e90505eff274aa4.dxil")]),
    (LIGHT, &[LIGHT_STEADY]),
];

const STEADY: &str = "LARP_STEADY_INDIRECT_LIGHT";
const LEAVES: &str = "LARP_STEADY_LEAVES";
const STRAIGHT: &str = "LARP_STEADY_STRAIGHT";

fn on(said: &str) -> bool {
    matches!(said.trim().to_ascii_lowercase().as_str(), "1" | "on" | "true" | "yes")
}

/// What `LARP_STEADY_LEAVES` says (`None`: it is not set). Off unless asked for.
fn leaves_asked(said: Option<&str>) -> bool {
    said.is_some_and(on)
}

/// Whether [`LIGHT_LEAVES`] stands for [`LIGHT_STEADY`], where that runs at all.
fn steady_leaves() -> bool {
    static ASKED: OnceLock<bool> = OnceLock::new();
    *ASKED.get_or_init(|| leaves_asked(std::env::var(LEAVES).ok().as_deref()))
}

/// What `LARP_STEADY_STRAIGHT` says; without it only an RTX 50 has [`LIGHT_STRAIGHT`]: an RTX 5070 Ti was 5 % faster with it, an RTX 2080 slower with
/// one much like it (measured by napfkuchen1), and nobody has timed the others.
fn straight_asked(said: Option<&str>, blackwell: bool) -> bool {
    match said.map(str::trim) {
        Some("0") => false,
        Some("1") => true,
        _ => blackwell,
    }
}

/// Whether [`LIGHT_STRAIGHT`] stands for [`LIGHT_STEADY`]: on an RTX 50, or as `LARP_STEADY_STRAIGHT` says (to compare on another card).
fn straight() -> bool {
    // (The card is asked every time: whoever comes before it is chosen must not settle it.)
    static SAID: OnceLock<Option<String>> = OnceLock::new();
    straight_asked(SAID.get_or_init(|| std::env::var(STRAIGHT).ok()).as_deref(), super::card::is_blackwell())
}

/// Whether the pack's own [`LIGHT`] runs: unless `steady_indirect_light` is on in settings.ini, or, where that says nothing,
/// `LARP_STEADY_INDIRECT_LIGHT`.
fn light_stays() -> bool {
    static STAYS: OnceLock<bool> = OnceLock::new();
    *STAYS.get_or_init(|| {
        let chosen = crate::settings::wanted(larp_game::settings::Target::Ours(larp_game::settings::Ours::SteadyLight));
        let enabled = chosen.map_or_else(|| std::env::var(STEADY).is_ok_and(|v| on(&v)), |v| v != 0.0);
        if enabled {
            tracing::info!("PC renderer: steady indirect light is on");
            if steady_leaves() {
                tracing::info!("PC renderer: leaves and whatever sways keep a few frames of it too ({LEAVES})");
            }
        } else {
            tracing::info!("PC renderer: steady indirect light is off: light from other surfaces keeps as few frames as the title does");
        }
        !enabled
    })
}

/// Which built-in [`LIGHT`] build runs: steady when requested (with `leaves`, the one that steadies what sways too; else with `straight`, the one that
/// is faster on some cards), short-history with `probe_weights` when Max Ray Tracing keeps the material mask IGN dither, otherwise `None` (the pack's own).
fn light_choice(stays: bool, leaves: bool, raw: bool, straight: bool) -> Option<&'static [u8]> {
    if !stays {
        Some(if leaves {
            LIGHT_LEAVES
        } else if straight {
            LIGHT_STRAIGHT
        } else {
            LIGHT_STEADY
        })
    } else if raw {
        Some(LIGHT_SHORT)
    } else {
        None
    }
}

/// The choice for a process that reads no settings.ini.
pub(super) fn told() -> (&'static str, &'static str) {
    (STEADY, if light_stays() { "0" } else { "1" })
}

/// Another name when others of these run, as [`super::pack::ours`]: after an update, or after the player's switch, the programs are compiled before
/// play and not in it.
pub(super) fn named() -> super::compiled::Name {
    let stays = light_stays();
    let choice = light_choice(stays, steady_leaves(), super::raw::wanted(), straight());
    let base = named_for(choice);
    normals::named(leaves::named(with_cones(base, use_signed_cones())))
}

fn named_for(light: Option<&'static [u8]>) -> super::compiled::Name {
    use super::compiled::name;
    let base = named_without(Some(LIGHT));
    match light {
        Some(code) => name(name(base, &LIGHT.to_le_bytes()), blake3::hash(code).as_bytes()),
        None => base,
    }
}

fn with_cones(base: super::compiled::Name, enabled: bool) -> super::compiled::Name {
    use super::compiled::name;
    if !enabled {
        return base;
    }
    name(name(base, &BENT_CONES.to_le_bytes()), blake3::hash(SIGNED_CONES).as_bytes())
}

fn named_without(stays: Option<u64>) -> super::compiled::Name {
    use super::compiled::{NAMELESS, name};
    RENEWED.iter().filter(|r| Some(r.0) != stays).fold(NAMELESS, |of, (hash, forms)| {
        forms.iter().fold(name(of, &hash.to_le_bytes()), |of, code| name(of, blake3::hash(code).as_bytes()))
    })
}

fn word(bytes: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A part of a program's container.
fn part<'a>(code: &'a [u8], name: &[u8; 4]) -> Option<&'a [u8]> {
    let parts = word(code, 28)?.min(64) as usize;
    let part = (0..parts).filter_map(|i| word(code, 32 + 4 * i)).map(|at| at as usize).find(|&at| code.get(at..at + 4) == Some(name))?;
    code.get(part + 8..part + 8 + word(code, part + 4)? as usize)
}

/// Whether a program wants a card that traces rays out of it (`D3D_SHADER_REQUIRES_RAYTRACING_TIER_1_1`). A pack for a card without has none.
fn traces(code: &[u8]) -> bool {
    part(code, b"SFI0").and_then(|wants| word(wants, 0)).is_some_and(|wants| wants & 0x10_0000 != 0)
}

/// Resource binding signature of everything a program declares to bind (the `PSV0` part of its container), in order:
/// `[ResType, Space, LowerBound, UpperBound, ResKind, ResFlags]` (where `ResKind`/`ResFlags` come from `PSVResourceBindInfo1`
/// when `entry_size >= 24`, preventing a `Texture2D` from ever matching a `TypedBuffer` at the same register/space).
fn declared(code: &[u8]) -> Option<Vec<[u32; 6]>> {
    let data = part(code, b"PSV0")?;
    let list = 4 + word(data, 0)? as usize;
    let count = word(data, list)? as usize;
    if count == 0 {
        return Some(Vec::new());
    }
    let size = word(data, list + 4)? as usize;
    if size < 16 || count > data.len().saturating_sub(list + 8) / size {
        return None;
    }
    let mut all = (0..count)
        .map(|n| {
            let at = list + 8 + n * size;
            let kind = if size >= 20 { word(data, at + 16)? } else { 0 };
            let flags = if size >= 24 { word(data, at + 20)? } else { 0 };
            Some([word(data, at)?, word(data, at + 4)?, word(data, at + 8)?, word(data, at + 12)?, kind, flags])
        })
        .collect::<Option<Vec<_>>>()?;
    all.sort_unstable();
    Some(all)
}

/// The newer code for program `hash`, of which a pack has `code`.
pub(super) fn of(hash: u64, stage: Stage, code: &[u8]) -> Option<&'static [u8]> {
    if hash == BENT_CONES {
        return signed_cones(stage, code, use_signed_cones());
    }
    if hash == LIGHT {
        let runs = light_of(stage, code, light_stays(), steady_leaves(), super::raw::wanted(), straight());
        static TOLD: std::sync::Once = std::sync::Once::new();
        if runs.is_some_and(|code| std::ptr::eq(code, LIGHT_STRAIGHT)) {
            TOLD.call_once(|| tracing::info!("PC renderer: steady indirect light runs the build that is faster on an RTX 50 ({STRAIGHT})"));
        }
        return runs;
    }
    of_with(hash, stage, code, true).or_else(|| normals::of(hash, stage, code))
}

fn light_of(stage: Stage, code: &[u8], stays: bool, leaves: bool, raw: bool, straight: bool) -> Option<&'static [u8]> {
    if stage != Stage::Compute {
        return None;
    }
    let chosen = light_choice(stays, leaves, raw, straight)?;
    let there = declared(code)?;
    (declared(chosen).as_ref() == Some(&there) && (traces(code) || !traces(chosen))).then_some(chosen)
}

fn signed_cones(stage: Stage, code: &[u8], enabled: bool) -> Option<&'static [u8]> {
    if !enabled || stage != Stage::Compute {
        return None;
    }
    // PSVRuntimeInfo2 adds the three thread dimensions after 36 bytes.
    fn group(code: &[u8]) -> Option<[u32; 3]> {
        let psv = part(code, b"PSV0")?;
        (word(psv, 0)? >= 48).then_some([word(psv, 40)?, word(psv, 44)?, word(psv, 48)?])
    }
    if group(code)? != group(SIGNED_CONES)? || traces(code) != traces(SIGNED_CONES) || declared(code)? != declared(SIGNED_CONES)? {
        return None;
    }
    Some(SIGNED_CONES)
}

fn of_with(hash: u64, stage: Stage, code: &[u8], stays: bool) -> Option<&'static [u8]> {
    if stage != Stage::Compute || hash == LIGHT && stays {
        return None;
    }
    let forms = RENEWED.iter().find(|r| r.0 == hash)?.1;
    let there = declared(code)?;
    forms.iter().copied().find(|new| declared(new).as_ref() == Some(&there) && (traces(code) || !traces(new)))
}

#[cfg(test)]
mod light;
#[cfg(test)]
mod tiles;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn signed_cones_require_a_matching_dispatch_and_a_separate_cache_key() {
        let base = named_without(Some(LIGHT));
        assert_eq!(with_cones(base, false), base);
        assert_ne!(with_cones(base, true), base);
        let code = SIGNED_CONES;
        assert!(signed_cones(Stage::Compute, code, true).is_some());
        assert!(signed_cones(Stage::Compute, code, false).is_none());
        assert!(signed_cones(Stage::Pixel, code, true).is_none());
        assert!(signed_cones(Stage::Compute, &[], true).is_none());
        let mut other = code.to_vec();
        let psv = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
        other[psv + 40] ^= 1;
        assert!(signed_cones(Stage::Compute, &other, true).is_none());
        other[psv + 40] ^= 1;
        let list = psv + 4 + word(&other, psv).unwrap() as usize;
        other[list + 8 + 8] ^= 1;
        assert!(signed_cones(Stage::Compute, &other, true).is_none());
    }

    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn signed_cones_fit_the_existing_pack() {
        let pack = super::super::pack::Pack::open(&super::super::pack::tests::real()).unwrap();
        let program = pack.program(BENT_CONES, Stage::Compute).unwrap();
        assert!(signed_cones(Stage::Compute, &program.code, true).is_some());
    }

    #[test]
    fn a_newer_program_takes_the_place_of_one_that_binds_the_same() {
        for (hash, forms) in RENEWED {
            for (n, form) in forms.iter().enumerate() {
                assert!(form.starts_with(b"DXBC") && u32::from_le_bytes(form[24..28].try_into().unwrap()) as usize == form.len(), "{hash:016x}");
                assert!(!declared(form).unwrap().is_empty());
                // Each form for its own kind of pack, whatever else is in the code there.
                assert_eq!(of_with(hash, Stage::Compute, form, false).unwrap().as_ptr(), forms[n].as_ptr(), "{hash:016x}");
            }
            assert!(of_with(hash, Stage::Pixel, forms[0], false).is_none());
        }
        let light_form = RENEWED.iter().find(|r| r.0 == LIGHT).unwrap().1[0];
        assert!(of_with(LIGHT, Stage::Compute, light_form, true).is_none());
    }

    #[test]
    fn the_light_is_left_to_the_pack_only_where_that_is_asked_for() {
        assert!(["1", " on ", "ON", "true", "yes"].iter().all(|said| on(said)));
        assert!(!["", "0", "off", "false", "10"].iter().any(|said| on(said)));
    }

    #[test]
    fn another_choice_has_another_name() {
        let names = [None, Some(LIGHT), Some(RENEWED[0].0)].map(named_without);
        assert!(names[0] != names[1] && names[1] != names[2] && names[0] != names[2]);
        assert_eq!(names[0], named_without(Some(0)), "one that is not here changes nothing");
        let steady = named_for(light_choice(false, false, false, false));
        let leaves = named_for(light_choice(false, true, false, false));
        let short = named_for(light_choice(true, false, true, false));
        let pack = named_for(light_choice(true, false, false, false));
        assert!(steady != short && steady != pack && short != pack);
        assert!(leaves != steady && leaves != short && leaves != pack);
        assert_eq!(steady, named_for(light_choice(false, false, true, false)));
        // Without the steady light there are no steadier leaves.
        assert_eq!([short, pack], [named_for(light_choice(true, true, true, false)), named_for(light_choice(true, true, false, false))]);
    }

    #[test]
    fn steadier_leaves_are_off_unless_asked_for() {
        assert!(!leaves_asked(None));
        assert!(!["", "0", "off", "false", "no", "2"].iter().any(|said| leaves_asked(Some(said))));
        assert!(["1", " On ", "true", "yes"].iter().all(|said| leaves_asked(Some(said))));
    }

    #[test]
    fn steadier_leaves_bind_the_same_and_only_run_with_the_steady_light() {
        assert!(LIGHT_LEAVES.starts_with(b"DXBC") && u32::from_le_bytes(LIGHT_LEAVES[24..28].try_into().unwrap()) as usize == LIGHT_LEAVES.len());
        assert_ne!(LIGHT_LEAVES, LIGHT_STEADY);
        assert_eq!(declared(LIGHT_LEAVES), declared(LIGHT_STEADY));
        assert_eq!(traces(LIGHT_LEAVES), traces(LIGHT_STEADY));
        for raw in [false, true] {
            assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, false, true, raw, false).unwrap().as_ptr(), LIGHT_LEAVES.as_ptr());
        }
        assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, true, true, false, false), None);
        assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, true, true, true, false).unwrap().as_ptr(), LIGHT_SHORT.as_ptr());
        assert_eq!(light_of(Stage::Pixel, LIGHT_STEADY, false, true, false, false), None);
    }

    #[test]
    fn the_straight_build_is_for_an_rtx_50_and_whoever_asks() {
        let said = [(None, true, true), (None, false, false), (Some("0"), true, false), (Some(" 1 "), false, true), (Some(""), false, false)];
        for (said, blackwell, runs) in said {
            assert_eq!(straight_asked(said, blackwell), runs, "{said:?} {blackwell}");
        }
        let others = ["NVIDIA GeForce RTX 4090", "NVIDIA GeForce RTX 3080", "NVIDIA GeForce RTX 2080", "AMD Radeon RX 9070 XT"];
        for (name, runs) in others.map(|name| (name, false)).into_iter().chain([("NVIDIA GeForce RTX 5070 Ti", true)]) {
            let of = light_of(Stage::Compute, LIGHT_STEADY, false, false, false, straight_asked(None, crate::render::card::is_blackwell_name(name))).unwrap();
            assert_eq!(of.as_ptr(), if runs { LIGHT_STRAIGHT } else { LIGHT_STEADY }.as_ptr(), "{name}");
        }
    }

    #[test]
    fn the_straight_build_binds_the_same_and_has_another_name() {
        assert!(LIGHT_STRAIGHT.starts_with(b"DXBC") && u32::from_le_bytes(LIGHT_STRAIGHT[24..28].try_into().unwrap()) as usize == LIGHT_STRAIGHT.len());
        assert_eq!((declared(LIGHT_STRAIGHT), traces(LIGHT_STRAIGHT)), (declared(LIGHT_STEADY), traces(LIGHT_STEADY)));
        assert_ne!(named_for(light_choice(false, false, false, true)), named_for(light_choice(false, false, false, false)));
        // It stands for the steady light alone: with steadier leaves, without the steady light and with Max Ray Tracing nothing changes.
        for (stays, leaves, raw) in [(false, true, false), (false, true, true), (true, false, false), (true, false, true), (true, true, true)] {
            assert_eq!(light_choice(stays, leaves, raw, true).map(<[u8]>::as_ptr), light_choice(stays, leaves, raw, false).map(<[u8]>::as_ptr));
        }
    }

    #[test]
    fn light_short_matches_light_bindings_and_only_runs_for_max_rt_when_steady_is_off() {
        assert!(LIGHT_SHORT.starts_with(b"DXBC") && u32::from_le_bytes(LIGHT_SHORT[24..28].try_into().unwrap()) as usize == LIGHT_SHORT.len());
        assert_eq!(declared(LIGHT_SHORT), declared(LIGHT_STEADY));
        assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, true, false, false, false), None);
        assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, true, false, true, false).unwrap().as_ptr(), LIGHT_SHORT.as_ptr());
        assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, false, false, false, false).unwrap().as_ptr(), LIGHT_STEADY.as_ptr());
        assert_eq!(light_of(Stage::Compute, LIGHT_STEADY, false, false, true, false).unwrap().as_ptr(), LIGHT_STEADY.as_ptr());
        assert_eq!(light_of(Stage::Pixel, LIGHT_STEADY, true, false, true, false), None);
    }

    #[test]
    fn one_that_binds_anything_else_stays() {
        let (hash, forms) = RENEWED[0];
        let mut other = forms[0].to_vec();
        let part = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
        let list = part + 4 + u32::from_le_bytes(other[part..part + 4].try_into().unwrap()) as usize;
        other[list + 8 + 8] ^= 1;
        assert!(of(hash, Stage::Compute, &other).is_none());
        assert!(of(hash, Stage::Compute, b"no container").is_none());
        assert!(of(hash ^ 1, Stage::Compute, forms[0]).is_none());
        for n in 0..forms[0].len().min(4096) {
            let _ = declared(&forms[0][..n]);
        }
    }

    #[test]
    fn one_with_different_resource_kind_stays() {
        let (hash, forms) = RENEWED[0];
        let mut other = forms[0].to_vec();
        let psv = other.windows(4).position(|w| w == b"PSV0").unwrap() + 8;
        let list = psv + 4 + u32::from_le_bytes(other[psv..psv + 4].try_into().unwrap()) as usize;
        let entry_size = u32::from_le_bytes(other[list + 4..list + 8].try_into().unwrap()) as usize;
        assert!(entry_size >= 24, "expected PSVResourceBindInfo1 (24-byte entries)");
        // Flip ResKind (Texture2D vs TypedBuffer) on the first resource binding while keeping ResType/Space/Register identical.
        other[list + 8 + 16] ^= 1;
        assert!(of(hash, Stage::Compute, &other).is_none());
    }

    /// The pack of this PC has every one of them in a form there is a newer one for.
    #[test]
    #[ignore = "needs the pack of the game's programs"]
    fn every_one_has_its_place_in_the_real_pack() {
        let pack = super::super::pack::Pack::open(&super::super::pack::tests::real()).unwrap();
        for (hash, forms) in RENEWED {
            let program = pack.program(hash, Stage::Compute).unwrap();
            let code = &program.code[..];
            // With steady light off, check that the pack still accepts the contact fix when enabled.
            let replacement = of_with(hash, Stage::Compute, code, false).unwrap();
            assert!(forms.contains(&replacement), "{hash:016x}");
            if hash != LIGHT || !light_stays() {
                assert!(code == replacement, "{hash:016x}");
            }
        }
    }
}
