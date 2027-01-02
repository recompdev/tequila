//! Makes `render.pack` from the player's own game files: every program of the game as a PC program (docs/MAKING_THE_PACK.md).
//!
//! The game's programs go through the translator of the classic version (`larp-shader`) as they do there, and where `shaders/replace` has a
//! program, that is taken ([`ours`]): so both versions draw the same picture. A program that cannot be made is told with its reason and left
//! out, and the others go on. (The pack and its maker come from Darner, `darner-pack`, GPL-3.0-or-later.)
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fs::File;
use std::io::{Read as _, Seek, SeekFrom, Write};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::Duration;

use larp_shader::emit::{self, HostShader};
use larp_shader::{Container, FourCC, HwStage, NativeProgram};
use pack_dedup::How;

mod ballots;
/// What single programs of the game need on a PC (`LARP_PACK_CORRECTIONS`), and two options.
pub mod corrections;
// (By the name the shared pieces of its tests have for it.)
#[cfg(test)]
use corrections::compute;
mod eh_tuning_rows;
mod strands;
pub mod bindings;
pub mod eh_abi_bridge;
mod handed;
/// Those of the corrections that the translation takes, in the console's own code.
mod repairs;
mod ours;
/// What divides the address of the raw loads of ours (`LARP_PACK_DXIL_ALIGN`).
pub mod raw_align;
/// The passes that only make a program cheaper (`LARP_PACK_SSA_SAVINGS`).
pub mod ssa_passes;
pub mod pack_dedup;

const TAG: &[u8; 8] = b"HUSTLER2";
const HEAD: u64 = 16;
const ENTRY: u64 = 56;
/// The renderer's slot of nothing behind the game's own views (`render/views.rs`, `NULL`); the arena's view is the next one.
const NULL_VIEW: u32 = 606_782;
/// The last slot of its heap.
const LAST_VIEW: u32 = 999_999;
/// Some of the game's programs nest deep.
const STACK: usize = 64 << 20;
/// Programs the list at the front of the pack has room for. (The game has some 28,000.)
const ROOM: u64 = 1 << 16;

/// The kind of card the programs are for: a pack for one kind is not right for another.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Card {
    pub nvidia: bool,
    pub amd: bool,
    /// The most lanes of a wave.
    pub lanes: u32,
    /// It works with 16-bit floats by itself (`Native16BitShaderOpsSupported`): Tequila's measured tuning of single programs wants that.
    pub half: bool,
    pub blackwell: bool,
    pub rdna2: bool,
    pub rx_9000: bool,
    /// The game runs under Wine or Proton.
    pub wine: bool,
    /// Darner f45d664 (GPL-3.0-or-later). DXR 1.1 is unavailable on this card.
    pub no_rays: bool,
}

impl Card {
    /// What else it is, by the words [`Card`]'s own word has for it.
    fn also(&mut self) -> [(&'static str, &mut bool); 6] {
        let Self { half, blackwell, rdna2, rx_9000, wine, no_rays, .. } = self;
        [("half", half), ("blackwell", blackwell), ("rdna2", rdna2), ("rx9000", rx_9000), ("wine", wine), ("without-rays", no_rays)]
    }
}

impl std::fmt::Display for Card {
    /// One word, for the name of a file: `nvidia-32+half`.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let maker = if self.nvidia { "nvidia" } else if self.amd { "amd" } else { "other" };
        write!(f, "{maker}-{}", self.lanes)?;
        let mut all = *self;
        all.also().iter().filter(|(_, is)| **is).try_for_each(|(word, _)| write!(f, "+{word}"))
    }
}

impl std::str::FromStr for Card {
    type Err = ();

    fn from_str(word: &str) -> Result<Self, ()> {
        let mut words = word.split('+');
        let (maker, lanes) = words.next().and_then(|w| w.split_once('-')).ok_or(())?;
        let lanes = lanes.parse().map_err(|_| ())?;
        let mut card = matches!(maker, "nvidia" | "amd" | "other").then_some(Self { nvidia: maker == "nvidia", amd: maker == "amd", lanes, ..Self::default() }).ok_or(())?;
        for word in words {
            *card.also().into_iter().find(|(known, _)| *known == word).ok_or(())?.1 = true;
        }
        Ok(card)
    }
}

/// The renderer's number of a stage.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum Stage {
    Quad = 0,
    Vertex = 1,
    Pixel = 2,
    Compute = 3,
    Mesh = 4,
}

/// A program for the pack.
pub struct Made {
    pub hash: u64,
    pub stage: Stage,
    pub bindings: Vec<u8>,
    pub code: Vec<u8>,
    /// It is one we wrote.
    pub ours: bool,
    /// Its form: [`USUAL`], [`JOINED`], or one of the second forms ([`REFLECTIONS`] and on).
    pub form: u8,
    /// Something to say of it, though it is made: why ours was not taken.
    pub note: Option<String>,
}

pub const USUAL: u8 = 0;
/// Half of a pair that hands on only what is read: a pixel program under its hash, or a mesh program under a key ([`numbered`]). What it binds
/// stands with the usual form.
pub const JOINED: u8 = 2;
/// Half of a pair that hands its 16-bit values on two to a dword, as the console does: a mesh or a pixel program under its hash. The renderer
/// takes it where both of a pair have one and they fit. What it binds stands with the usual form.
pub const PACKED: u8 = 3;
/// The second forms, 80 to 95: a program as a setting wants it, whole and with bindings of its own. The renderer takes one in the place of the
/// usual form while that setting is on (`native/docs/MAKING_THE_PACK.md` lists them).
///
/// This one: the translation that hands Ray Reconstruction the title's reflection rays raw (`emit::translate_rr_raw`; Max Ray Tracing, Beer).
pub const REFLECTIONS: u8 = 80;
/// The version of a shadow program that leaves the noise of its rays to Ray Reconstruction (`shaders/replace/raw`).
pub const RAW: u8 = 81;
/// The translation of the game's own program where the usual form is one of ours: for whoever wants that one left out.
pub const TITLES: u8 = 82;
/// Ours in the terms of the translation (`shaders/native`), which stands in the usual form: the renderer takes this one unless it is told not to.
pub const NATIVE: u8 = 83;
/// The same for the packed form ([`PACKED`]).
pub const NATIVE_PACKED: u8 = 84;

/// One that could not be made. `stage` is not known of what is no program at all.
#[derive(Clone, Debug)]
pub struct Missing {
    pub hash: u64,
    pub stage: Option<Stage>,
    pub why: String,
}

#[derive(Default, Debug)]
pub struct Went {
    /// How many of each stage, by its number, and how many of all are ours.
    pub made: [usize; 5],
    pub ours: usize,
    /// Joined forms, of mesh and of pixel programs.
    pub joined: usize,
    /// Packed forms, of mesh and of pixel programs.
    pub packed: usize,
    /// Raw reflection programs, raw versions of ours, and translations beside ours.
    pub reflections: usize,
    pub raw: usize,
    pub titles: usize,
    /// Ours in the terms of the translation, of both forms.
    pub native: usize,
    /// Programs that were made otherwise than they should have been, and why.
    pub notes: Vec<(u64, String)>,
    /// Of all, those a start before this one had made.
    pub kept: usize,
    pub missing: Vec<Missing>,
}

/// Every different container in the files of the game in folder `game`, with its [`hash`], in one order whichever thread was first.
pub fn of_game(game: &Path, threads: usize) -> std::io::Result<Vec<(u64, Vec<u8>)>> {
    let all = Mutex::new(Vec::new());
    larp_archive::each(&larp_archive::files(game)?, threads, |s| {
        let one = (s.hash, s.container.to_vec());
        all.lock().unwrap_or_else(|e| e.into_inner()).push(one);
    })?;
    let mut all = all.into_inner().unwrap_or_else(|e| e.into_inner());
    all.sort_unstable_by_key(|c| c.0);
    Ok(all)
}

/// What a program is called: as the renderer does (`render/created.rs`).
pub fn hash(container: &[u8]) -> u64 {
    u64::from_be_bytes(*blake3::hash(container).as_bytes().first_chunk().expect("thirty-two are more"))
}

/// A digest of everything the programs of a pack come from but the game's files: a pack made with another one is to be made again, as far as
/// [`recipe`] says.
pub fn identity(card: Card) -> [u8; 32] {
    *blake3::hash(recipe(card).as_bytes()).as_bytes()
}

/// This crate, as far as a pack comes from it. ([`ballots`] is in the recipe of the cards whose packs it changes, and in no other.)
#[cfg(test)]
const MAKER: [&str; 5] = [include_str!("lib.rs"), include_str!("bindings.rs"), include_str!("handed.rs"), include_str!("ours.rs"), include_str!("pack_dedup.rs")];
/// The version of it (0.7.1's) that makes the same packs for every card with rays: a player who has one of those keeps it, which saves the half hour
/// of the pipelines behind it. When what this crate makes changes for those cards, [`MAKER`] takes its place (or a copy of what it is then), and a
/// change that leaves the packs as they are only needs `the_maker_makes_what_it_made`'s word.
const MADE_AS: [&str; 4] = [
    include_str!("../made-as/lib.rs.txt"),
    include_str!("../made-as/bindings.rs.txt"),
    include_str!("../made-as/handed.rs.txt"),
    include_str!("../made-as/ours.rs.txt"),
];
/// The same for the cards without rays, whose packs held this crate as it was when they were made: `lib.rs` as it stood before [`ballots`] came.
const MADE_WITHOUT_RAYS: [&str; 4] =
    [include_str!("../made-as/lib-without-rays.rs.txt"), include_str!("bindings.rs"), include_str!("handed.rs"), include_str!("ours.rs")];

/// In the recipe of every card since the RenoDX programs ask for the calibration buffer in their binding data (`bindings.rs`, bit 2 of the packed
/// shifts): no pack from before has it, so all of them are made again. Counted up when that changes.
const CALIBRATION: &[u8] = b"calibration b13 space50 1";

/// Whether pixel programs run in waves of 64 lanes on a card, where the console's have 32: on AMD's with more than 32. (Intel's and NVIDIA's packs
/// stay as they are.)
fn wide_pixels(amd: bool, lanes: u32) -> bool {
    amd && lanes > 32
}

/// The game's programs whose own code has another stretch in it since packs were made (`larp-shader`'s `emit/by_hash/code.rs`, which is data and not
/// among its [`larp_shader::sources`]), each with how many times that changed. A pack from before is used on, and only these are made again. Whoever
/// adds a stretch there, or changes one, says so here.
const STRETCHES: [(u64, u64); 14] = [
    // The pictures of a lens, the blur around it, and "PAUSE", on a screen wider than 16:9.
    (0x4feb_144b_5ca8_0b1f, 1),
    (0xc5ed_13ea_331f_b787, 1),
    (0x768b_3b09_838c_cf17, 1),
    (0xd775_4b8e_1866_57c7, 1),
    (0x9932_994f_a054_f8b4, 1),
    (0x67f5_88b1_9deb_97a1, 1),
    (0xd70e_c263_638e_7cc4, 1),
    (0x640b_1ce3_f47f_acfe, 1),
    (0x4875_3c13_d394_68a0, 1),
    (0x0fe2_a2b5_0c7f_cd19, 1),
    (0xa8c1_5d25_bd53_72b5, 1),
    (0x467e_87cc_8691_a377, 1),
    (0x46cb_8297_277a_177f, 1),
    // The interface's alpha in the opening credits.
    (0x4763_1473_3171_7b20, 1),
];

/// The lines of [`STRETCHES`] in a recipe.
fn stretches() -> String {
    STRETCHES.iter().map(|(hash, times)| format!("\n{hash:016x} {times:016x}")).collect()
}

/// What the programs of a pack come from but the game's files. The first line is of all of them: the card, the translator, its switches (`LARP_*`
/// in the environment) and this crate. Then one of each program of ours: the program it stands for, and a digest of it; and one of each of
/// [`STRETCHES`]. Kept beside a pack, it tells the next maker what of that pack is as it would make it ([`Before`]).
pub fn recipe(card: Card) -> String {
    recipe_as(card, How::now(card))
}

fn recipe_as(card: Card, how: How) -> String {
    set_card(card);
    let mut all = blake3::Hasher::new();
    let mut part = |b: &[u8]| {
        all.update(&(b.len() as u64).to_le_bytes()).update(b);
    };
    part(card.to_string().as_bytes());
    larp_shader::sources().iter().for_each(|s| part(s.as_bytes()));
    part(&emit::settings_hash(&emit::effective_settings()));
    if card.no_rays { MADE_WITHOUT_RAYS } else { MADE_AS }.iter().for_each(|s| part(s.as_bytes()));
    part(CALIBRATION);
    if wide_pixels(card.amd, card.lanes) {
        part(include_str!("ballots.rs").as_bytes());
    }
    // (Nothing while no pass is asked for: the packs from before are used on.)
    if let Some(savings) = ssa_passes::Savings::of_environment(ssa_passes::Driver::of(card)).fingerprint() {
        part(&savings);
    }
    // (None as a rule, packed forms or not: a pack from before that has them is the same to the renderer, and making all anew for the room takes long.)
    how.words().iter().for_each(|word| part(word.as_bytes()));
    let of = |digest: &[u8; 32]| u64::from_be_bytes(*digest.first_chunk().expect("thirty-two are more"));
    let ours = ours::digests(card.no_rays).iter().map(|(hash, digest)| format!("\n{hash:016x} {:016x}", of(digest))).collect::<String>();
    let mut recipe = format!("all {}{ours}", all.finalize().to_hex());
    // Separate recipe entries allow incremental rebuilds of just these two programs.
    if strands::enabled() {
        let version = of(blake3::hash(include_bytes!("strands.rs")).as_bytes());
        for hash in strands::HASHES {
            recipe.push_str(&format!("\n{hash:016x} {version:016x}"));
        }
    }
    recipe.push_str(&turned_off(&emit::switched_off()));
    eh_tuning_rows::recipe(&mut recipe);
    repairs::recipe(&mut recipe);
    raw_align::recipe(&mut recipe, card);
    // (Last: a pack from before there were stretches ends here.)
    recipe.push_str(&stretches());
    recipe
}

/// A line for each program that a switch has made otherwise ([`emit::switched_off`]): a pack from before it is made again for these alone.
fn turned_off(programs: &[u64]) -> String {
    programs.iter().map(|hash| format!("\n{hash:016x} off")).collect()
}

/// A pack another version made of the same game for the same card, and its [`recipe`].
#[derive(Clone, Copy)]
pub struct Before<'a> {
    pub pack: &'a Path,
    pub recipe: &'a str,
}

impl Before<'_> {
    /// The programs that come out otherwise now. `None`: all may.
    fn changed(&self, now: &str) -> Option<HashSet<u64>> {
        let (then, now): (Vec<_>, Vec<_>) = (self.recipe.lines().collect(), now.lines().collect());
        (then.first()? == now.first()?).then_some(())?;
        let (then, now): (HashSet<_>, HashSet<_>) = (then.into_iter().skip(1).collect(), now.into_iter().skip(1).collect());
        then.symmetric_difference(&now).map(|line| u64::from_str_radix(line.split(' ').next()?, 16).ok()).collect()
    }
}

/// Says for which card programs are made from now on, in the whole process, and how the renderer lays out its heap.
pub fn set_card(card: Card) {
    emit::set_view_heap_limit(LAST_VIEW);
    emit::set_view_title_limit(NULL_VIEW);
    emit::set_host_nvidia(card.nvidia);
    emit::set_host_amd(card.amd);
    emit::set_host_max_wave(card.lanes);
    // (The rest of what Tequila's classic renderer tells the translator of a card, `larp-gpu`'s `host.rs`.)
    emit::set_host_native_16bit(card.half);
    emit::set_host_blackwell(card.blackwell);
    emit::set_host_rdna2(card.rdna2);
    emit::set_host_wine(card.wine);
    // The native renderer makes its table of strides with the heap, or does not start.
    emit::set_lane_picks_checked(card.wine);
    // (By the numbers of one of them.)
    emit::set_host_rx_9000(if card.rx_9000 { 0x1002 } else { 0 }, if card.rx_9000 { 0x7550 } else { 0 });
    ssa_passes::choose(card);
    raw_align::choose(card);
}

fn native(container: &[u8]) -> Result<NativeProgram, String> {
    let c = Container::parse(container).map_err(|e| e.to_string())?;
    let part = c.part(FourCC::DXIL).ok_or("no program in it")?;
    let all = larp_shader::native_programs(part.data).map_err(|e| e.to_string())?;
    all.into_iter().find(|p| matches!(p.stage, HwStage::Vs | HwStage::Ps | HwStage::Cs | HwStage::Ms)).ok_or_else(|| "no program of a stage the renderer has".to_owned())
}

/// Runs a step of the converter; a panic in it is that program's fault alone.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f)).unwrap_or_else(|e| {
        let said = e.downcast_ref::<String>().map(String::as_str).or_else(|| e.downcast_ref::<&str>().copied());
        Err(format!("the converter gave up: {}", said.unwrap_or("no reason")))
    })
}

/// A translated program that looks at all lanes of a wave, where the card's pixel programs have more than the console's 32 ([`ballots`]). One the
/// console itself runs with 64 (`wave64`) means the low word where it reads that alone.
fn with_whole_ballots(code: Vec<u8>, stage: Stage, wave64: bool) -> Vec<u8> {
    let wanted = matches!(stage, Stage::Pixel | Stage::Quad) && !wave64 && wide_pixels(emit::host_is_amd(), emit::host_max_wave());
    if wanted { changed_or_not(code, ballots::look_at_both_ballot_words) } else { code }
}

/// `code` as `change` makes it, or as it is: where there is nothing to change, and where that fails.
fn changed_or_not(code: Vec<u8>, change: impl FnOnce(&[u8]) -> Option<Vec<u8>>) -> Vec<u8> {
    guarded(|| Ok(change(&code))).ok().flatten().unwrap_or(code)
}

/// The translation of the program in `container`, a pixel program also with the quad mask; `heap`: with every view looked up in the heap,
/// nothing of the tables in the root signature.
fn translated(container: &[u8], quad: bool, heap: bool) -> Result<HostShader, String> {
    let made = || if quad { emit::translate_quad_masked(container) } else { emit::translate(container) };
    guarded(|| if heap { emit::with_promote_cbvs_disabled(made) } else { made() }.map_err(|e| e.to_string()))
}

/// The sun shadow's tile programs, the depth pass and the classifier: with views of theirs in the root signature whole tiles of 16 x 16 lit pixels
/// come out shadowed. The classic version runs them as translated, with every view looked up in the heap, and not ours (`larp-gpu`,
/// `pipeline/host.rs`, `sun_tile_lean_compute_guard`).
const SUN_TILES: [u64; 2] = [0x2f03_a2df_1050_3cef, 0x9991_e29f_eaa2_6e3e];

/// As the classic version chooses (`larp-gpu`, `pipeline.rs`, `unbounded_cbv`): a program that reads constants at places its code works out
/// would read past them through a root view, which has no bound, so it has its views in the heap. And whether it is that.
fn chosen(container: &[u8], quad: bool) -> Result<(HostShader, bool), String> {
    if SUN_TILES.contains(&hash(container)) {
        return translated(container, quad, true).map(|host| (host, true));
    }
    let usual = translated(container, quad, false)?;
    if usual.unbounded_promoted_cbv().is_none() { Ok((usual, false)) } else { translated(container, quad, true).map(|host| (host, true)) }
}

/// The program of `container` as the renderer wants it, a pixel program also with the quad mask, and before them their other forms. A mesh
/// program that hands on more than a PC's may hands on the position alone; [`joined`] makes its others. ([`set_card`] first.)
pub fn program(hash: u64, container: &[u8], tight: &Tight) -> Vec<Result<Made, Missing>> {
    // (Whole or not at all: where a form of the repaired program cannot be made, all of them are the game's.)
    if let Some(repaired) = repairs::repaired(hash, container) {
        let made = program_as_it_is(hash, &repaired, tight);
        if made.iter().all(Result::is_ok) {
            return made;
        }
        eprintln!("{hash:016x}: its repair does not translate, it stays as the game has it");
    }
    program_as_it_is(hash, container, tight)
}

fn program_as_it_is(hash: u64, container: &[u8], tight: &Tight) -> Vec<Result<Made, Missing>> {
    let native = match guarded(|| native(container)) {
        Ok(native) => native,
        Err(why) => return vec![Err(Missing { hash, stage: None, why })],
    };
    let stage = match native.stage {
        HwStage::Vs => Stage::Vertex,
        HwStage::Ms => Stage::Mesh,
        HwStage::Cs => Stage::Compute,
        _ => Stage::Pixel,
    };
    // The translated version contains the live HDR branch and serves SDR too.
    // An unrelated hand-written replacement would silently omit that branch.
    let calibration = emit::hdr_join::needs_layer_constants(hash);
    let titles = |stage: Stage, form: u8, note: Option<String>| -> Result<Made, String> {
        let (host, _) = chosen(container, stage == Stage::Quad)?;
        let bindings = bindings::written_for(&host, &native, Some(hash))?;
        let (mut code, mut note) = (host.dxil, note);
        // (Not where others work on the translation's own code: the finer hair, and the HDR branch.)
        if let Some(ssa) = tight.ssa.filter(|_| form == USUAL && !calibration && !strands::HASHES.contains(&hash)) {
            match pack_dedup::by_ssa(ssa, container, stage == Stage::Quad, &code) {
                Ok(other) => code = other,
                Err(why) => note = Some(note.map_or_else(String::new, |n| n + "; ") + "the other backend is not taken: " + &why),
            }
        }
        let stock = Made { hash, stage, bindings, code: with_whole_ballots(code, stage, native.wave64), ours: false, form, note };
        Ok(eh_abi_bridge::translate_or_stock(stock, container))
    };
    let missing = |why: String| Missing { hash, stage: Some(stage), why };
    // Darner f45d664 (GPL-3.0-or-later). The regular translation and raw RT forms
    // still contain inline queries. Only emit the compatible program for these sites.
    if tight.no_rays && stage == Stage::Compute && let Some(own) = ours::without_rays(hash) {
        let make = || {
            let host = replaced(&own, container, &native)?;
            Ok(Made { hash, stage, bindings: bindings::written(&host, &native)?, code: raw_align::aligned(hash, host.dxil), ours: true, form: USUAL, note: None })
        };
        return vec![make().map_err(missing)];
    }
    let mut out: Vec<_> = reflections(hash, container, &native).map(|made| made.map_err(missing)).into_iter().collect();
    if let Some(raw) = ours::raw(hash).filter(|_| stage == Stage::Compute) {
        let raw = replaced(&raw, container, &native).and_then(|host| {
            Ok(Made { hash, stage, bindings: bindings::written(&host, &native)?, code: host.dxil, ours: true, form: RAW, note: None })
        });
        out.push(raw.map_err(|why| missing(format!("its raw version: {why}"))));
    }
    match ours::of(hash, native.stage).filter(|_| !calibration && !SUN_TILES.contains(&hash)).map(|own| replaced(own, container, &native)) {
        None => out.push(titles(stage, USUAL, None).map(|mut made| {
            eh_tuning_rows::tune(container, &native, &mut made);
            made
        }).map_err(missing)),
        Some(Ok(host)) => {
            let made = |code: Vec<u8>, bindings, form| Made { hash, stage, bindings, code, ours: true, form, note: None };
            match bindings::written(&host, &native) {
                Ok(bindings) => {
                    // (Of a program that does not translate there is none.)
                    out.extend(titles(stage, TITLES, None).ok().map(Ok));
                    out.push(Ok(made(host.dxil, bindings, USUAL)));
                }
                Err(why) => out.push(Err(missing(why))),
            }
        }
        // As in the classic version, the translation runs where ours does not fit.
        Some(Err(why)) => out.push(titles(stage, USUAL, Some(format!("ours is not taken: {why}"))).map_err(|e| missing(format!("{e}; ours: {why}")))),
    }
    if stage == Stage::Pixel {
        // (With the quad mask it is the translation's: ours leave no pixels out.)
        out.push(titles(Stage::Quad, USUAL, None).map_err(|why| Missing { hash, stage: Some(Stage::Quad), why }));
    }
    if strands::HASHES.contains(&hash) && strands::enabled()
        && let Some(base) = out.iter().flatten().find(|m| m.stage == stage && m.form == USUAL && !m.ours)
    {
        match guarded(|| strands::variant(hash, container, native.clone(), base)) {
            Ok(variant) => out.push(Ok(variant)),
            Err(why) => eprintln!("Native: fine hair unavailable for {hash:016x}: {why}"),
        }
    }
    if tight.has(container, stage) {
        out.extend(packed(hash, stage, container, &native, &out));
    }
    if !calibration && let Some(own) = ours::native(hash, native.stage) {
        beside(own, &mut out);
    }
    // (Behind all that compares with a translation or goes on from one.)
    out.iter_mut().flatten().filter(|m| !m.ours).for_each(|m| m.code = ssa_passes::saved(std::mem::take(&mut m.code)));
    out.iter_mut().flatten().filter(|m| m.ours).for_each(|m| m.code = raw_align::aligned(hash, std::mem::take(&mut m.code)));
    // (The usual form last: [`Pack::kept`] takes it for the sign that all of the program is there.)
    out.sort_by_key(|m| m.as_ref().is_ok_and(|m| m.form == USUAL));
    out
}

/// Adds `own`, which stands in the terms of the translation, for each form of that in `out`; or the reason why not.
fn beside(own: &ours::Native, out: &mut Vec<Result<Made, Missing>>) {
    let translation = |form: u8| out.iter().flatten().find(|m| m.form == form && !m.ours);
    let Some(usual) = translation(USUAL) else { return };
    let made = |of: &Made, form: u8| {
        let code = own.code_for(&of.code, &usual.bindings, form == NATIVE_PACKED)?;
        Ok(Made { hash: own.hash, stage: of.stage, bindings: usual.bindings.clone(), code: code.to_vec(), ours: true, form, note: None })
    };
    let both = [Some(made(usual, NATIVE)), translation(PACKED).map(|of| made(of, NATIVE_PACKED))];
    match both.into_iter().flatten().collect::<Result<Vec<_>, String>>() {
        Ok(both) => out.extend(both.into_iter().map(Ok)),
        Err(why) => out.iter_mut().flatten().filter(|m| m.form == USUAL).for_each(|m| m.note = Some(format!("ours is not taken: {why}"))),
    }
}

/// What the pairs hand on that are worth a packed form ([`PACKED`]): values of 16 bits among so many that the card holds few groups of the mesh
/// program at a time, between two programs the game compiled together ([`pairs`]).
#[derive(Default)]
pub struct Tight {
    pairs: HashSet<Vec<(String, u32, u8)>>,
    no_rays: bool,
    /// The backend that is asked for its code first.
    ssa: Option<&'static pack_dedup::Ssa>,
}

impl Tight {
    /// With as many components as this (the position has four more) a pair of texture clusters of an NVIDIA card holds eight groups of 128 vertices
    /// and more (`render/meshtrim.rs`), which is enough.
    const ENOUGH: u32 = 8;

    pub fn of<'a>(containers: impl Iterator<Item = &'a [u8]>, card: Card) -> Self {
        let (mut handed, mut taken) = (HashSet::new(), HashSet::new());
        for container in containers.filter(|_| card.nvidia) {
            let Some(outputs) = handed::stage(container) else { continue };
            let Ok(values) = handed::declared(container, outputs) else { continue };
            if values.iter().map(|v| v.2.count_ones()).sum::<u32>() > Self::ENOUGH && handed::halves(container, outputs) {
                if outputs { &mut handed } else { &mut taken }.insert(values);
            }
        }
        handed.retain(|values| taken.contains(values));
        Self { pairs: handed, no_rays: card.no_rays, ssa: How::now(card).ssa }
    }

    /// The same for a pack that is made so: without the packed forms there are no such pairs, and nobody looks for them.
    fn made<'a>(containers: impl Iterator<Item = &'a [u8]>, card: Card, how: How) -> Self {
        if how.packed { Self { ssa: how.ssa, ..Self::of(containers, card) } } else { Self { no_rays: card.no_rays, ssa: how.ssa, ..Self::default() } }
    }

    fn has(&self, container: &[u8], stage: Stage) -> bool {
        matches!(stage, Stage::Mesh | Stage::Pixel) && handed::declared(container, stage == Stage::Mesh).is_ok_and(|values| self.pairs.contains(&values))
    }
}

/// The packed forms ([`PACKED`]) of the program whose usual ones are in `usual`. One that cannot be made is none: the pair does without.
fn packed(hash: u64, stage: Stage, container: &[u8], native: &NativeProgram, usual: &[Result<Made, Missing>]) -> Vec<Result<Made, Missing>> {
    let stages: &[Stage] = match stage {
        Stage::Mesh => &[Stage::Mesh],
        Stage::Pixel => &[Stage::Pixel, Stage::Quad],
        _ => &[],
    };
    let of = |stage: Stage| -> Option<Made> {
        let usual = usual.iter().flatten().find(|m| m.stage == stage && m.form == USUAL)?;
        let made = |code: Vec<u8>| Made { hash, stage, bindings: Vec::new(), code, ours: usual.ours, form: PACKED, note: None };
        if usual.ours {
            let host = replaced(&ours::packed(hash)?, container, native).ok()?;
            return bindings::written(&host, native).is_ok_and(|b| b == usual.bindings).then(|| made(host.dxil));
        }
        // (Bound as the usual form is, whichever way that was: see `chosen`.)
        [false, true].into_iter().find_map(|heap| {
            let host = guarded(|| emit::translate_packed(container, stage == Stage::Quad, heap).map_err(|e| e.to_string())).ok()??;
            bindings::written(&host, native).is_ok_and(|b| b == usual.bindings).then_some(host)
        })
        .map(|host| made(host.dxil))
    };
    // (A pixel program needs both of its forms so, or a pair would change with the mask.)
    let made: Vec<Made> = stages.iter().filter_map(|&stage| of(stage)).collect();
    if made.len() == stages.len() { made.into_iter().map(Ok).collect() } else { Vec::new() }
}

/// Program `hash` as Max Ray Tracing wants it, if it is one of the five that differ, looking its views up as the usual translation does. An error
/// too where it comes out as that one: then the translator did not know it.
fn reflections(hash: u64, container: &[u8], native: &NativeProgram) -> Option<Result<Made, String>> {
    emit::rr_raw(hash).then(|| {
        let (usual, heap) = chosen(container, false)?;
        let made = || emit::translate_rr_raw(container, emit::RrRaw::default());
        let host = guarded(|| if heap { emit::with_promote_cbvs_disabled(made) } else { made() }.map_err(|e| e.to_string()))?;
        if host.dxil == usual.dxil {
            return Err("its raw form is the usual one".to_owned());
        }
        Ok(Made { hash, stage: Stage::Compute, bindings: bindings::written(&host, native)?, code: host.dxil, ours: false, form: REFLECTIONS, note: None })
    })
}

/// Our own program in the place of the translation.
///
/// That is the translation with every view looked up in the heap: ours were written for its words (`larp-gpu`, `shader_cache.rs`,
/// `replacement_abi`). The usual one leaves out the word of a table whose views it has all in the root signature, and ours then read the table
/// at nought: the lists of the sun's shadow tiles came out empty.
fn replaced(own: &ours::Ours, container: &[u8], native: &NativeProgram) -> Result<HostShader, String> {
    let host = translated(container, false, true).or_else(|why| own.interface(native).map_err(|e| format!("{why}; {e}")))?;
    own.put_into(host)
}

/// The key of the `n`th joined form of mesh program `hash` that a pack made here has, as `render/joined.rs` looks for it.
pub fn numbered(hash: u64, n: u32) -> u64 {
    hash ^ u64::from_le_bytes(*blake3::hash(&n.to_le_bytes()).as_bytes().first_chunk().expect("thirty-two are more"))
}

/// A program that may stand in a pair.
struct Whole<'c> {
    container: &'c [u8],
    /// What its usual form binds, by its stage; the renderer binds that for its other form too.
    binds: Vec<(Stage, Vec<u8>)>,
    /// The values it hands on (a mesh program) or takes (a pixel program), as the console's program declares them.
    declares: Vec<(String, u32, u8)>,
    /// The translation, whose signature says what it takes and reads.
    code: Vec<u8>,
}

/// One half of a pair to make: a mesh program that hands on what `pixel` reads, or a pixel program that takes only that.
struct Half<'a> {
    hash: u64,
    stage: Stage,
    of: &'a Whole<'a>,
    pixel: &'a Whole<'a>,
}

impl Half<'_> {
    fn made(&self) -> Result<Made, Missing> {
        let made = || -> Result<Made, String> {
            let repaired = repairs::repaired(self.hash, self.of.container);
            let container = repaired.as_deref().unwrap_or(self.of.container);
            let usual = self.of.binds.iter().find(|b| b.0 == self.stage).ok_or("its usual form is missing")?;
            let native = guarded(|| native(container))?;
            let link = |heap: bool| -> Result<HostShader, String> {
                guarded(|| match self.stage {
                    Stage::Mesh => emit::link_mesh(container, &self.of.code, &self.pixel.code, heap).map_err(|e| e.to_string())?.ok_or_else(|| "it hands on all it has".to_owned()),
                    stage => emit::link_pixel(container, stage == Stage::Quad, heap).map_err(|e| e.to_string()),
                })
            };
            // (Bound as the usual form is, whichever way that was: see `chosen`.)
            let same = |host: &HostShader| bindings::written_for(host, &native, Some(self.hash)).is_ok_and(|b| b == usual.1);
            let host = match link(false)? {
                host if same(&host) => host,
                _ => link(true).ok().filter(same).ok_or("it binds something else than the usual form")?,
            };
            let code = ssa_passes::saved(with_whole_ballots(host.dxil, self.stage, native.wave64));
            Ok(Made { hash: self.hash, stage: self.stage, bindings: Vec::new(), code, ours: false, form: JOINED, note: None })
        };
        made().map_err(|why| Missing { hash: self.hash, stage: Some(self.stage), why: format!("half of a pair: {why}") })
    }
}

/// The pairs that need it, of `large` (mesh programs that hand on too much) and `pixels`: each mesh program once for every set of values read
/// behind it, and each pixel program once.
///
/// Which programs the game puts together stands in its pipelines, and at a first start nobody has seen those. But the game compiles the two
/// of a pair together: the pixel program declares the very values the mesh program hands on. That finds all 85 pairs a list of 99,168 of its
/// pipelines has, and some that never come.
fn pairs<'a>(large: &'a BTreeMap<u64, Whole<'a>>, pixels: &'a HashMap<u64, Whole<'a>>, missing: &mut Vec<Missing>) -> Vec<Half<'a>> {
    let mut by_values: BTreeMap<&[(String, u32, u8)], Vec<u64>> = BTreeMap::new();
    pixels.iter().for_each(|(&hash, p)| by_values.entry(&p.declares).or_default().push(hash));
    // (Which one stands for its like is the same in every pack.)
    by_values.values_mut().for_each(|hashes| hashes.sort_unstable());
    let (mut out, mut behind) = (Vec::new(), BTreeSet::new());
    for (&hash, of) in large {
        let mut forms = BTreeMap::new();
        for pixel in by_values.get(&of.declares[..]).into_iter().flatten() {
            match handed::columns(of.container, &pixels[pixel].code) {
                Ok(columns) => {
                    forms.entry(columns).or_insert(&pixels[pixel]);
                    behind.insert(*pixel);
                }
                Err(why) => missing.push(Missing { hash, stage: Some(Stage::Mesh), why }),
            }
        }
        out.extend(forms.into_values().map(|pixel| Half { hash, stage: Stage::Mesh, of, pixel }));
    }
    for hash in behind {
        let of = &pixels[&hash];
        out.extend([Stage::Pixel, Stage::Quad].map(|stage| Half { hash, stage, of, pixel: of }));
    }
    out
}

/// Where a program lies in the pack.
#[derive(Clone, Copy)]
struct Entry {
    code: u32,
    at: u64,
    bindings: u32,
    /// The first bytes of a digest of both: whether what a stopped start left is what it wrote.
    mark: [u8; 24],
}

impl Entry {
    fn bytes(&self, (hash, stage, form): (u64, Stage, u8)) -> [u8; ENTRY as usize] {
        let mut out = [0; ENTRY as usize];
        out[..8].copy_from_slice(&hash.to_le_bytes());
        (out[8], out[9]) = (stage as u8, form);
        out[12..16].copy_from_slice(&self.code.to_le_bytes());
        out[16..24].copy_from_slice(&self.at.to_le_bytes());
        out[24..48].copy_from_slice(&self.mark);
        out[48..52].copy_from_slice(&self.bindings.to_le_bytes());
        out
    }

    fn read(row: &[u8; ENTRY as usize]) -> Option<((u64, Stage, u8), Self)> {
        let word = |at: usize| u32::from_le_bytes(*row[at..].first_chunk().expect("inside a row"));
        let long = |at: usize| u64::from_le_bytes(*row[at..].first_chunk().expect("inside a row"));
        let stage = [Stage::Quad, Stage::Vertex, Stage::Pixel, Stage::Compute, Stage::Mesh].into_iter().find(|&s| s as u8 == row[8])?;
        Some(((long(0), stage, row[9]), Self { code: word(12), at: long(16), bindings: word(48), mark: *row[24..].first_chunk().expect("inside a row") }))
    }
}

fn mark(bindings: &[u8], code: &[u8]) -> [u8; 24] {
    let mut digest = blake3::Hasher::new();
    digest.update(bindings).update(code);
    *digest.finalize().as_bytes().first_chunk().expect("thirty-two are more")
}

/// The pack as it grows: the programs behind a list that is written last, and beside it the rows of that list as they come (`journal`), so that
/// another start goes on behind the last program that is whole.
struct Pack {
    path: PathBuf,
    file: File,
    journal: File,
    at: u64,
    list: BTreeMap<(u64, Stage, u8), Entry>,
}

impl Pack {
    fn open(work: &Path, card: Card) -> std::io::Result<Self> {
        let open = |path: &Path| File::options().read(true).write(true).create(true).truncate(false).open(path);
        let savings = ssa_passes::Savings::of_environment(ssa_passes::Driver::of(card)).suffix() + &raw_align::suffix(card);
        let path = work.join(format!("programs-{card}{savings}"));
        let (mut file, mut journal) = (open(&path)?, open(&work.join(format!("list-{card}{savings}")))?);
        let mut rows = Vec::new();
        journal.read_to_end(&mut rows)?;
        let len = file.metadata()?.len();
        let (mut at, mut whole, mut list) = (HEAD + ENTRY * ROOM, 0, BTreeMap::new());
        file.seek(SeekFrom::Start(at.min(len)))?;
        let mut bytes = Vec::new();
        for row in rows.as_chunks::<{ ENTRY as usize }>().0 {
            let Some((key, entry)) = Entry::read(row) else { break };
            let size = u64::from(entry.bindings) + u64::from(entry.code);
            if entry.at != at || at + size > len {
                break;
            }
            bytes.resize(size as usize, 0);
            file.read_exact(&mut bytes)?;
            let (bindings, code) = bytes.split_at(entry.bindings as usize);
            if mark(bindings, code) != entry.mark {
                break;
            }
            (at, whole) = (at + size, whole + ENTRY);
            // (Pairs are made again: they are numbered in one go.)
            if key.2 != JOINED {
                list.insert(key, entry);
            }
        }
        file.set_len(at)?;
        journal.set_len(whole)?;
        file.seek(SeekFrom::Start(at))?;
        journal.seek(SeekFrom::Start(whole))?;
        Ok(Self { path, file, journal, at, list })
    }

    /// Takes over from a pack made before what comes out the same now: every program but those `changed`. Each goes whole or not at all, its usual form
    /// last, as one that is made does; what is damaged there is made again. (The pairs are too: they are numbered in one go.) Without `packed` the
    /// packed forms stay behind.
    fn take_over(&mut self, before: &Path, changed: &HashSet<u64>, packed: bool) -> std::io::Result<()> {
        let mut from = File::open(before)?;
        let mut head = [0; HEAD as usize];
        from.read_exact(&mut head)?;
        let count = u64::from(u32::from_le_bytes(*head[8..].first_chunk().expect("inside the head")));
        if head[..8] != TAG[..] || count > ROOM {
            return Ok(());
        }
        let mut rows = vec![0; (count * ENTRY) as usize];
        from.read_exact(&mut rows)?;
        let mut programs = BTreeMap::<u64, Vec<((u64, Stage, u8), Entry)>>::new();
        for row in rows.as_chunks::<{ ENTRY as usize }>().0 {
            let Some(one) = Entry::read(row) else { return Ok(()) };
            let (hash, stage, form) = one.0;
            // (Of a compute program form 3 is something else: `render/pack.rs`, `PLAIN`.)
            let unused = !packed && matches!(form, PACKED | NATIVE_PACKED) && stage != Stage::Compute;
            if form != JOINED && !unused && !changed.contains(&hash) && !self.list.contains_key(&one.0) {
                programs.entry(hash).or_default().push(one);
            }
        }
        // In the order they lie there: so it is read in one go.
        let mut programs: Vec<_> = programs.into_values().collect();
        programs.sort_by_key(|forms| forms.iter().map(|f| f.1.at).min());
        for mut forms in programs {
            forms.sort_by_key(|(key, entry)| (key.2 == USUAL, entry.at));
            let mut whole = Vec::new();
            for ((hash, stage, form), entry) in forms {
                from.seek(SeekFrom::Start(entry.at))?;
                let read = |n: u32| {
                    let mut bytes = Vec::new();
                    (&from).take(n.into()).read_to_end(&mut bytes).map(|_| bytes)
                };
                let (bindings, code) = (read(entry.bindings)?, read(entry.code)?);
                if mark(&bindings, &code) != entry.mark {
                    whole.clear();
                    break;
                }
                whole.push(Made { hash, stage, bindings, code, ours: false, form, note: None });
            }
            whole.iter().try_for_each(|m| self.put(m.hash, m))?;
        }
        Ok(())
    }

    /// What was made of program `hash` before, if all of it was.
    fn kept(&mut self, hash: u64) -> std::io::Result<Option<Vec<Made>>> {
        let of = |stage| self.list.get(&(hash, stage, USUAL)).map(|e| (stage, *e));
        let alone = [Stage::Vertex, Stage::Compute, Stage::Mesh].into_iter().find_map(of);
        let there: Vec<_> = match (alone, of(Stage::Pixel), of(Stage::Quad)) {
            (Some(one), ..) => vec![one],
            (None, Some(pixel), Some(quad)) => vec![pixel, quad],
            _ => return Ok(None),
        };
        let mut out = Vec::new();
        for (stage, entry) in there {
            let mut bindings = vec![0; entry.bindings as usize];
            let mut code = vec![0; entry.code as usize];
            self.file.seek(SeekFrom::Start(entry.at))?;
            self.file.read_exact(&mut bindings)?;
            self.file.read_exact(&mut code)?;
            let ours = stage != Stage::Quad && self.list.contains_key(&(hash, stage, TITLES));
            out.push(Made { hash, stage, bindings, code, ours, form: USUAL, note: None });
        }
        self.file.seek(SeekFrom::Start(self.at))?;
        Ok(Some(out))
    }

    fn put(&mut self, hash: u64, m: &Made) -> std::io::Result<()> {
        if self.list.len() as u64 == ROOM {
            return Err(std::io::Error::other("more programs than its list has room for"));
        }
        let entry = Entry { code: m.code.len() as u32, at: self.at, bindings: m.bindings.len() as u32, mark: mark(&m.bindings, &m.code) };
        let key = (hash, m.stage, m.form);
        self.file.write_all(&m.bindings)?;
        self.file.write_all(&m.code)?;
        self.journal.write_all(&entry.bytes(key))?;
        self.list.insert(key, entry);
        self.at += (m.bindings.len() + m.code.len()) as u64;
        Ok(())
    }

    /// Writes the list and gives the file the name `out`.
    fn finish(mut self, out: &Path) -> std::io::Result<()> {
        let mut head = TAG.to_vec();
        head.extend((self.list.len() as u32).to_le_bytes());
        head.extend([0; 4]);
        self.list.iter().for_each(|(&key, entry)| head.extend(entry.bytes(key)));
        self.file.seek(SeekFrom::Start(0))?;
        self.file.write_all(&head)?;
        self.file.sync_all()?;
        drop(self.file);
        std::fs::rename(&self.path, out)
    }
}

/// What the threads share.
struct State<'c> {
    pack: Pack,
    went: Went,
    failed: Option<std::io::Error>,
    /// How many joined forms each mesh program has so far.
    forms: HashMap<u64, u32>,
    /// The pixel programs, and the mesh programs that hand on too much: for the pairs.
    pixels: HashMap<u64, Whole<'c>>,
    large: BTreeMap<u64, Whole<'c>>,
}

/// Asked for every program before it goes in; what it refuses is missing.
pub type Check<'a> = &'a (dyn Fn(&Made) -> Result<(), String> + Sync);

impl State<'_> {
    fn add(&mut self, made: Result<Made, Missing>, is_kept: bool) {
        let m = match made {
            Ok(_) if self.failed.is_some() => return,
            Ok(m) => m,
            Err(missing) => return self.went.missing.push(missing),
        };
        let mut key = m.hash;
        if m.form == JOINED && m.stage == Stage::Mesh {
            // (Without a gap, whichever could not be made: so the renderer looks for them.)
            let n = self.forms.entry(m.hash).or_default();
            key = numbered(m.hash, *n);
            *n += 1;
        }
        if !is_kept && let Err(e) = self.pack.put(key, &m) {
            self.failed = Some(e);
            return;
        }
        self.went.made[m.stage as usize] += usize::from(m.form == USUAL);
        self.went.joined += usize::from(m.form == JOINED);
        self.went.packed += usize::from(m.form == PACKED);
        self.went.reflections += usize::from(m.form == REFLECTIONS);
        self.went.raw += usize::from(m.form == RAW);
        self.went.titles += usize::from(m.form == TITLES);
        self.went.native += usize::from(matches!(m.form, NATIVE | NATIVE_PACKED));
        self.went.ours += usize::from(m.ours && m.form == USUAL);
        self.went.notes.extend(m.note.map(|note| (m.hash, note)));
        self.went.kept += usize::from(is_kept);
    }
}

fn checked(made: Result<Made, Missing>, check: Check<'_>) -> Result<Made, Missing> {
    made.and_then(|m| match check(&m) {
        Ok(()) => Ok(m),
        Err(why) => Err(Missing { hash: m.hash, stage: Some(m.stage), why }),
    })
}

/// Runs `one` for every number below `count` on `threads` threads with room for the converter, and tells this thread's `tell` how many are done.
fn each(count: usize, threads: usize, one: &(dyn Fn(usize) + Sync), tell: &dyn Fn(usize)) -> std::io::Result<()> {
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|s| {
        let work = || {
            loop {
                let n = next.fetch_add(1, Relaxed);
                if n >= count {
                    break;
                }
                one(n);
                done.fetch_add(1, Relaxed);
            }
        };
        let mut all = Vec::new();
        for _ in 0..threads.clamp(1, count.max(1)) {
            match std::thread::Builder::new().name("make-pack".into()).stack_size(STACK).spawn_scoped(s, work) {
                Ok(thread) => all.push(thread),
                // (Those there are do it.)
                Err(e) if all.is_empty() => return Err(e),
                Err(_) => break,
            }
        }
        while all.iter().any(|t| !t.is_finished()) {
            std::thread::sleep(Duration::from_millis(50));
            tell(done.load(Relaxed));
        }
        Ok(())
    })
}

/// Makes the pack at `out` from `containers`, each with its [`hash`], on `threads` threads. What it has made stays in the folder `work` (on the
/// same disk as `out`), where another start of the same maker goes on from it. What is the same in the pack `before` is taken from there. `tell` hears how much of how much is done, from this thread. The file is
/// there whole or not at all; an error is one of the disk, never of a program.
pub fn make<C: AsRef<[u8]> + Sync>(
    containers: &[(u64, C)],
    card: Card,
    work: &Path,
    out: &Path,
    threads: usize,
    before: Option<Before<'_>>,
    check: Check<'_>,
    tell: &dyn Fn(u64, u64),
) -> Result<Went, String> {
    make_as(containers, card, How::now(card), work, out, threads, before, check, tell)
}

#[allow(clippy::too_many_arguments)]
fn make_as<C: AsRef<[u8]> + Sync>(
    containers: &[(u64, C)],
    card: Card,
    how: How,
    work: &Path,
    out: &Path,
    threads: usize,
    before: Option<Before<'_>>,
    check: Check<'_>,
    tell: &dyn Fn(u64, u64),
) -> Result<Went, String> {
    set_card(card);
    if pack_dedup::asks_in_vain() {
        eprintln!("Native: LARP_PACK_SSA is set, but this build has no other backend; the translator makes the pack");
    }
    let of = |e: std::io::Error| format!("{}: {e}", out.display());
    let mut seen = HashSet::new();
    let containers: Vec<(u64, &[u8])> = containers.iter().map(|c| (c.0, c.1.as_ref())).filter(|c| seen.insert(c.0)).collect();
    // (The pairs, which take as long as a few hundred programs.)
    let total = (containers.len() + containers.len() / 50) as u64;
    let mut pack = Pack::open(work, card).map_err(of)?;
    if let Some((pack_before, changed)) = before.and_then(|b| Some((b.pack, b.changed(&recipe_as(card, how))?))) {
        // (One that cannot be read is no loss: then all of them are made.)
        match pack.take_over(pack_before, &changed, how.packed) {
            Err(e) if e.kind() == std::io::ErrorKind::StorageFull => return Err(of(e)),
            _ => {}
        }
    }
    let tight = Tight::made(containers.iter().map(|c| c.1), card, how);
    let state = Mutex::new(State { pack, went: Went::default(), failed: None, forms: HashMap::new(), pixels: HashMap::new(), large: BTreeMap::new() });
    let hold = || state.lock().unwrap_or_else(|e| e.into_inner());

    let program = |n: usize| {
        let (hash, container) = containers[n];
        let kept = {
            let mut state = hold();
            if state.failed.is_some() {
                return;
            }
            state.pack.kept(hash).unwrap_or_else(|e| {
                state.failed = Some(e);
                None
            })
        };
        let is_kept = kept.is_some();
        let made = kept.map_or_else(|| program(hash, container, &tight).into_iter().map(|m| checked(m, check)).collect(), |kept| kept.into_iter().map(Ok).collect::<Vec<_>>());
        // (Ours are the whole program and stand in no pair that needs this.)
        let good = || made.iter().filter_map(|m| m.as_ref().ok()).filter(|m| m.form == USUAL);
        let first = good().next().filter(|m| !m.ours);
        let pixel = first.filter(|m| m.stage == Stage::Pixel);
        let large = first.filter(|m| m.stage == Stage::Mesh && handed::too_much(container, &m.code).unwrap_or(false));
        let large_one = large.is_some();
        let whole = large.or(pixel).map(|m| {
            let binds = good().map(|m| (m.stage, m.bindings.clone())).collect();
            handed::declared(container, large_one).and_then(|declares| Ok(Whole { container, binds, declares, code: handed::signatures(&m.code)? }))
        });
        let mut state = hold();
        match whole {
            Some(Ok(whole)) if large_one => drop(state.large.insert(hash, whole)),
            Some(Ok(whole)) => drop(state.pixels.insert(hash, whole)),
            _ => {}
        }
        made.into_iter().for_each(|m| state.add(m, is_kept));
    };
    let mut all = each(containers.len(), threads, &program, &|done| tell(done as u64, total));

    if all.is_ok() {
        let (pixels, large) = {
            let mut state = hold();
            (std::mem::take(&mut state.pixels), std::mem::take(&mut state.large))
        };
        let mut missing = Vec::new();
        let halves = pairs(&large, &pixels, &mut missing);
        hold().went.missing.extend(missing);
        let half = |n: usize| {
            let half: &Half<'_> = &halves[n];
            let made = checked(half.made(), check);
            hold().add(made, false);
        };
        let from = containers.len() as u64;
        all = each(halves.len(), threads, &half, &|done| tell(from + (total - from) * done as u64 / halves.len().max(1) as u64, total));
    }

    let State { pack, mut went, failed, .. } = state.into_inner().unwrap_or_else(|e| e.into_inner());
    if card.no_rays && let Some(m) = went.missing.iter().find(|m| ours::without_rays(m.hash).is_some()) {
        return Err(format!("cannot build the non-DXR program {:016x}: {}", m.hash, m.why));
    }
    all.and(failed.map_or(Ok(()), Err)).and_then(|()| pack.finish(out)).map_err(of)?;
    tell(total, total);
    went.missing.sort_by_key(|m| (m.hash, m.stage));
    if let Some(saved) = ssa_passes::take_total() {
        eprintln!("{}: {saved}", ssa_passes::SWITCH);
    }
    if let Some(aligned) = raw_align::take_total() {
        eprintln!("{}: {aligned}", raw_align::SWITCH);
    }
    Ok(went)
}

#[cfg(test)]
mod packed_tests;
#[cfg(test)]
mod tests {
    use super::*;

    const CARD: Card = Card { nvidia: true, amd: false, lanes: 32, half: true, blackwell: false, rdna2: false, rx_9000: false, wine: false, no_rays: false };
    /// The card is the process's, not a test's: whoever sets one holds this.
    static CARD_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn a_kind_of_card_is_one_word() {
        for card in [CARD, Card { no_rays: true, ..CARD }, Card { nvidia: false, amd: true, lanes: 64, ..Card::default() }, Card { nvidia: false, amd: false, lanes: 16, ..Card::default() }] {
            assert_eq!(card.to_string().parse(), Ok(card));
        }
        assert_eq!("".parse::<Card>(), Err(()));
        assert_eq!("matrox-32".parse::<Card>(), Err(()));
        assert_eq!((CARD.to_string().as_str(), "amd-64+rdna2+wine".parse()), ("nvidia-32+half", Ok(Card { amd: true, lanes: 64, rdna2: true, wine: true, ..Card::default() })));
        assert_eq!(["nvidia-32+", "nvidia-32+quarter"].map(str::parse::<Card>), [Err(()); 2]);
    }

    /// A pack of 0.7.1 is used on: the pack this makes for a card with rays was compared with it: the same programs in the same places, 62 joined halves written another way. (Since
    /// then only the packed forms are left out as a rule: 649 of the game's programs were made before and after, and all else was the same to the byte; so was
    /// the pack with `LARP_MESH_PACK=1`.) Whoever changes a file of [`MAKER`]
    /// compares again (`make-pack --against`), then either writes the new word here or makes [`MADE_AS`] the new files. Where the packs do change for all
    /// cards, as they did for the calibration buffer, [`CALIBRATION`] is what makes them again, and the new word goes here. ([`repairs`] came since: only
    /// the programs it has a line in the recipe for come out otherwise, and each of them is made again by that line.)
    #[test]
    fn the_maker_makes_what_it_made() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let word = |files: &[&str]| {
            let mut all = blake3::Hasher::new();
            // (Without this test's own word.)
            files.iter().flat_map(|f| f.lines()).filter(|l| !l.contains("LOOKED_AT: &str")).for_each(|l| _ = all.update(l.as_bytes()).update(b"\n"));
            all.finalize().to_hex()[..16].to_owned()
        };
        const LOOKED_AT: &str = "f646f8bbbc28a0bf";
        assert_eq!(word(&MAKER), LOOKED_AT);
        // A card without rays has packs of its own.
        assert_ne!(identity(CARD), identity(Card { no_rays: true, ..CARD }));
    }

    /// Only the packs of AMD's cards with waves of 64 lanes are made again for [`ballots`]: all others have the recipe of cb7343ea, with rays and without,
    /// but for [`STRETCHES`], which came later and are made again alone, and for [`CALIBRATION`], for which every pack is made again once.
    #[test]
    fn only_wide_amd_cards_have_another_digest() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        // (The four files in the recipe of a card without rays, by their digest: cb7343ea's, but for `bindings.rs`, which has the calibration buffer since.)
        let mut files = blake3::Hasher::new();
        MADE_WITHOUT_RAYS.iter().for_each(|f| _ = files.update(f.as_bytes()));
        assert_eq!(files.finalize().to_hex().as_str(), "31e04af697f2eff4938feade0c70e31638097875943d0a5d47cb2ce2fb0671fb");
        // The recipe as cb7343ea wrote it.
        let before = |card: Card, calibration: bool| -> [u8; 32] {
            set_card(card);
            let mut all = blake3::Hasher::new();
            let mut part = |b: &[u8]| {
                all.update(&(b.len() as u64).to_le_bytes()).update(b);
            };
            part(card.to_string().as_bytes());
            larp_shader::sources().iter().for_each(|s| part(s.as_bytes()));
            part(&emit::settings_hash(&emit::effective_settings()));
            if card.no_rays { MADE_WITHOUT_RAYS } else { MADE_AS }.iter().for_each(|s| part(s.as_bytes()));
            if calibration {
                part(CALIBRATION);
            }
            if let Some(savings) = ssa_passes::Savings::of_environment(ssa_passes::Driver::of(card)).fingerprint() {
                part(&savings);
            }
            let of = |digest: &[u8; 32]| u64::from_be_bytes(*digest.first_chunk().expect("thirty-two are more"));
            let ours = ours::digests(card.no_rays).iter().map(|(hash, digest)| format!("\n{hash:016x} {:016x}", of(digest))).collect::<String>();
            // (The finer hair's two programs came later as well, on lines of their own.)
            let version = of(blake3::hash(include_bytes!("strands.rs")).as_bytes());
            let hair = strands::HASHES.iter().filter(|_| strands::enabled()).map(|hash| format!("\n{hash:016x} {version:016x}")).collect::<String>();
            let mut recipe = format!("all {}{ours}{hair}", all.finalize().to_hex());
            eh_tuning_rows::recipe(&mut recipe);
            repairs::recipe(&mut recipe);
            raw_align::recipe(&mut recipe, card);
            *blake3::hash(format!("{recipe}{}", stretches()).as_bytes()).as_bytes()
        };
        for (word, same) in [
            ("nvidia-32+half", true),
            ("nvidia-32", true),
            ("nvidia-32+half+blackwell", true),
            ("nvidia-32+half+wine", true),
            ("other-32+half", true),
            ("other-16", true),
            ("amd-32+half", true),
            ("amd-64+half", false),
            ("amd-64+half+rdna2", false),
        ] {
            let card: Card = word.parse().unwrap();
            for card in [card, Card { no_rays: true, ..card }] {
                assert_eq!(identity(card) == before(card, true), same, "{card}");
                assert_ne!(identity(card), before(card, false), "a pack without the calibration buffer is not used on: {card}");
            }
        }
    }

    #[test]
    fn only_pixels_of_wide_amd_cards_are_changed_and_a_failure_changes_nothing() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let code = ballots::tests::synthetic_pixel_container("cmp_zero");
        let other = ballots::look_at_both_ballot_words(&code).unwrap();
        for (word, stage, wave64, changed) in [
            ("amd-64+half", Stage::Pixel, false, true),
            ("amd-64+half", Stage::Quad, false, true),
            // The console's own program of 64 lanes.
            ("amd-64+half", Stage::Pixel, true, false),
            ("amd-64+half", Stage::Compute, false, false),
            ("amd-32+half", Stage::Pixel, false, false),
            ("other-32+half", Stage::Pixel, false, false),
            ("nvidia-32+half", Stage::Pixel, false, false),
        ] {
            set_card(word.parse().unwrap());
            assert!(with_whole_ballots(code.clone(), stage, wave64) == if changed { &other[..] } else { &code[..] }, "{word} {stage:?} {wave64}");
        }
        assert!(changed_or_not(code.clone(), |_| None) == code);
        assert!(changed_or_not(code.clone(), |_| panic!("a fault of the patch")) == code);
    }

    /// A mesh program and a pixel program with the same nine components between them. `half`: whether four of them have 16 bits.
    fn pair(half: bool, names: [&str; 2]) -> [Vec<u8>; 2] {
        use super::handed::tests::{part, parts};
        [(b"OSG1", 13u32), (b"ISG1", 0)].map(|(which, kind)| {
            let mut p = part(&[("SV_Position", 0, 1, 0, 15, 0), (names[0], 0, 0, 1, 15, 0), (names[1], 0, 0, 2, 15, 0), (names[1], 1, 0, 3, 1, 0)]);
            if half {
                p[8 + 32 + 16] = 6;
            }
            parts(&[(which, &p), (b"DXIL", &(kind << 16 | 0x66).to_le_bytes())])
        })
    }

    #[test]
    fn both_programs_of_a_pair_with_halves_are_packed_or_none() {
        let [mesh, pixel] = pair(true, ["COLOR", "TEXCOORD"]);
        let [other, _] = pair(true, ["COLOR", "NORMAL"]);
        let [whole, whole_pixel] = pair(false, ["BLENDWEIGHT", "TEXCOORD"]);
        let all = [&mesh, &pixel, &other, &whole, &whole_pixel];
        let tight = Tight::of(all.iter().map(|c| &c[..]), CARD);
        assert!(tight.has(&mesh, Stage::Mesh) && tight.has(&pixel, Stage::Pixel));
        // Nobody takes what the third hands on, and the last two have no halves.
        assert!(!tight.has(&other, Stage::Mesh) && !tight.has(&whole, Stage::Mesh) && !tight.has(&whole_pixel, Stage::Pixel));
        // (Another make of card holds them elsewhere.)
        let amd = Card { nvidia: false, amd: true, lanes: 64, ..CARD };
        assert!(!Tight::of(all.iter().map(|c| &c[..]), amd).has(&mesh, Stage::Mesh));
    }

    #[test]
    fn a_pack_has_packed_forms_only_when_asked() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let [mesh, pixel] = pair(true, ["COLOR", "TEXCOORD"]);
        let tight = |packed| Tight::made([&mesh[..], &pixel].into_iter(), CARD, How { packed, ssa: None });
        assert!(tight(true).has(&mesh, Stage::Mesh) && tight(true).has(&pixel, Stage::Pixel));
        assert!(!tight(false).has(&mesh, Stage::Mesh) && !tight(false).has(&pixel, Stage::Pixel));
        assert!(Tight::made([&mesh[..]].into_iter(), Card { no_rays: true, ..CARD }, How::default()).no_rays);
        // Every way has a recipe of its own, and one pack is not taken for another.
        let ssa = Some(&pack_dedup::tests::FITS);
        let ways = [How::default(), How { packed: true, ssa: None }, How { packed: false, ssa }, How { packed: true, ssa }];
        let recipes = ways.map(|how| recipe_as(CARD, how));
        for (i, one) in recipes.iter().enumerate() {
            for (j, other) in recipes.iter().enumerate() {
                assert_eq!(Before { pack: Path::new(""), recipe: one }.changed(other), (i == j).then(HashSet::new));
            }
        }
    }

    /// The pack is smaller by exactly the packed forms, and what else is in it is the same.
    #[test]
    fn packed_forms_stay_behind_in_the_pack_before() {
        let at = Folder::new("unpacked");
        let [old, with, without] = ["old", "with", "without"].map(|f| at.0.join(f));
        [&old, &with, &without].iter().for_each(|f| std::fs::create_dir_all(f).unwrap());
        let of = |stage, form, code: &[u8]| Made { form, bindings: if form == PACKED { Vec::new() } else { vec![7; 5] }, ..one(3 + u64::from(stage != Stage::Mesh), stage, code) };
        let plain = Made { form: PACKED, ..one(9, Stage::Compute, b"a plain alternate") };
        let packed = [of(Stage::Mesh, PACKED, b"mesh, packed"), of(Stage::Mesh, NATIVE_PACKED, b"ours, packed"), of(Stage::Pixel, PACKED, b"pixel, packed"), of(Stage::Quad, PACKED, b"masked, packed")];
        let usual = [of(Stage::Mesh, NATIVE, b"ours"), plain, of(Stage::Mesh, USUAL, b"mesh"), of(Stage::Pixel, USUAL, b"pixel"), of(Stage::Quad, USUAL, b"masked"), one(9, Stage::Compute, b"compute")];
        let mut pack = Pack::open(&old, CARD).unwrap();
        packed.iter().chain(&usual).for_each(|m| pack.put(m.hash, m).unwrap());
        let before = at.0.join("render.pack");
        pack.finish(&before).unwrap();
        let taken = |work: &Path, packed| {
            let mut pack = Pack::open(work, CARD).unwrap();
            pack.take_over(&before, &HashSet::new(), packed).unwrap();
            let list: BTreeMap<_, _> = pack.list.iter().map(|(key, e)| (*key, e.mark)).collect();
            (pack.at, list)
        };
        let ((large, all), (small, rest)) = (taken(&with, true), taken(&without, false));
        assert_eq!((all.len(), rest.len()), (packed.len() + usual.len(), usual.len()));
        assert_eq!(large - small, packed.iter().map(|m| (m.bindings.len() + m.code.len()) as u64).sum::<u64>());
        assert!(usual.iter().all(|m| rest[&(m.hash, m.stage, m.form)] == all[&(m.hash, m.stage, m.form)]));
    }

    struct Folder(PathBuf);

    impl Folder {
        fn new(name: &str) -> Self {
            let at = std::env::temp_dir().join(format!("larp-pack-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&at);
            std::fs::create_dir_all(&at).unwrap();
            Self(at)
        }
    }

    impl Drop for Folder {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn one(hash: u64, stage: Stage, code: &[u8]) -> Made {
        Made { hash, stage, bindings: vec![7; 5], code: code.to_vec(), ours: false, form: USUAL, note: None }
    }

    #[test]
    fn what_is_no_program_is_missing_and_the_pack_is_still_made() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let at = Folder::new("missing");
        let out = at.0.join("render.pack");
        let told = std::cell::Cell::new((0, 0));
        let containers = [(1, b"no container"), (2, b"no container"), (1, b"no container")];
        let went = make(&containers, CARD, &at.0, &out, 2, None, &|_| Ok(()), &|done, total| told.set((done, total))).unwrap();
        assert_eq!(went.missing.iter().map(|m| m.hash).collect::<Vec<_>>(), [1, 2]);
        assert_eq!(told.get(), (2, 2));
        let pack = std::fs::read(&out).unwrap();
        assert_eq!((&pack[..8], &pack[8..16]), (&TAG[..], &[0; 8][..]));
    }

    #[test]
    fn a_stopped_pack_goes_on_behind_the_last_whole_program() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let at = Folder::new("stopped");
        let mut pack = Pack::open(&at.0, CARD).unwrap();
        for m in [one(3, Stage::Compute, b"three"), one(4, Stage::Pixel, b"four"), one(4, Stage::Quad, b"four, masked"), one(5, Stage::Pixel, b"five"), one(6, Stage::Mesh, b"six")] {
            pack.put(m.hash, &m).unwrap();
        }
        pack.put(99, &Made { form: JOINED, ..one(6, Stage::Mesh, b"a pair") }).unwrap();
        let (path, end) = (pack.path.clone(), pack.at);
        drop(pack);
        // Half a row more, as a stop in the middle leaves it; and nothing of it is lost.
        let suffix = ssa_passes::Savings::of_environment(ssa_passes::Driver::of(CARD)).suffix() + &raw_align::suffix(CARD);
        std::fs::File::options().append(true).open(at.0.join(format!("list-{CARD}{suffix}"))).unwrap().write_all(&[1; 20]).unwrap();
        let mut pack = Pack::open(&at.0, CARD).unwrap();
        assert_eq!((pack.at, pack.list.len()), (end, 5));
        assert_eq!(pack.kept(3).unwrap().unwrap()[0].code, b"three");
        assert_eq!(pack.kept(4).unwrap().unwrap().iter().map(|m| m.stage).collect::<Vec<_>>(), [Stage::Pixel, Stage::Quad]);
        // One form of two, and none.
        assert!(pack.kept(5).unwrap().is_none() && pack.kept(7).unwrap().is_none());
        drop(pack);
        // The last bytes did not reach the disk: what lies before them stays.
        std::fs::File::options().write(true).open(&path).unwrap().set_len(end - 8).unwrap();
        assert_eq!(Pack::open(&at.0, CARD).unwrap().list.len(), 5);
        // The second program is damaged: the first stays.
        let mut bytes = std::fs::read(&path).unwrap();
        bytes[(HEAD + ENTRY * ROOM) as usize + 12] ^= 1;
        std::fs::write(&path, bytes).unwrap();
        assert_eq!(Pack::open(&at.0, CARD).unwrap().list.len(), 1);
        // Another kind of card begins anew.
        assert!(Pack::open(&at.0, Card { nvidia: false, amd: true, lanes: 64, ..Card::default() }).unwrap().list.is_empty());
    }

    #[test]
    fn what_did_not_change_is_taken_from_the_pack_before() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let at = Folder::new("before");
        let (old, new) = (at.0.join("old"), at.0.join("new"));
        [&old, &new].iter().for_each(|f| std::fs::create_dir_all(f).unwrap());
        let mut pack = Pack::open(&old, CARD).unwrap();
        let made = [
            Made { form: TITLES, ..one(3, Stage::Compute, b"three, the title's") },
            one(3, Stage::Compute, b"three"),
            one(4, Stage::Pixel, b"four"),
            one(4, Stage::Quad, b"four, masked"),
            one(5, Stage::Compute, b"five"),
            one(6, Stage::Compute, b"six"),
            Made { form: JOINED, ..one(4, Stage::Pixel, b"half of a pair") },
        ];
        made.iter().for_each(|m| pack.put(m.hash, m).unwrap());
        let six = pack.list[&(6, Stage::Compute, USUAL)].at;
        let before = at.0.join("render.pack");
        pack.finish(&before).unwrap();
        let mut bytes = std::fs::read(&before).unwrap();
        bytes[six as usize] ^= 1;
        std::fs::write(&before, bytes).unwrap();

        let mut pack = Pack::open(&new, CARD).unwrap();
        pack.put(4, &one(4, Stage::Pixel, b"four")).unwrap();
        pack.take_over(&before, &HashSet::from([5]), false).unwrap();
        assert_eq!(pack.kept(3).unwrap().unwrap()[0].code, b"three");
        assert!(pack.list.contains_key(&(3, Stage::Compute, TITLES)));
        assert_eq!(pack.kept(4).unwrap().unwrap().iter().map(|m| &m.code[..]).collect::<Vec<_>>(), [&b"four"[..], b"four, masked"]);
        // Five changed, six is damaged, and the pairs are made again.
        assert!(pack.kept(5).unwrap().is_none() && pack.kept(6).unwrap().is_none());
        assert_eq!(pack.list.len(), 4);
        // A start that was stopped goes on with what was taken over.
        drop(pack);
        assert_eq!(Pack::open(&new, CARD).unwrap().list.len(), 4);
        std::fs::write(&before, b"no pack").unwrap();
        assert!(Pack::open(&new, CARD).unwrap().take_over(&before, &HashSet::new(), false).is_err());
    }

    #[test]
    fn a_recipe_says_what_changed() {
        let _guard = CARD_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let now = recipe(CARD);
        let before = |recipe: &str| Before { pack: Path::new(""), recipe }.changed(&now);
        assert_eq!(before(&now), Some(HashSet::new()));
        assert!(now.lines().count() > 100 && before("") == None && before("all 00") == None);
        // One of ours was another one, and one is new since.
        let mut lines: Vec<_> = now.lines().map(str::to_owned).collect();
        let hash = |line: &str| u64::from_str_radix(&line[..16], 16).unwrap();
        let (other, new) = (hash(&lines[2]), hash(&lines[5]));
        lines[2].replace_range(17.., "0123456789abcdef");
        lines.remove(5);
        assert_eq!(before(&lines.join("\n")), Some(HashSet::from([other, new])));
        assert!(recipe(Card { lanes: 64, ..CARD }).lines().next() != now.lines().next());
        assert_eq!(identity(CARD), *blake3::hash(now.as_bytes()).as_bytes());
        // A pack from before there were stretches has them made again, and nothing else.
        let of_old = before(now.strip_suffix(&stretches()).unwrap()).unwrap();
        assert_eq!(of_old, STRETCHES.iter().map(|s| s.0).collect());
        assert!(ours::digests(false).iter().all(|(hash, _)| !of_old.contains(hash)));
    }

    #[test]
    fn the_list_is_sorted_and_names_every_program() {
        let at = Folder::new("list");
        let mut pack = Pack::open(&at.0, CARD).unwrap();
        for m in [one(9, Stage::Mesh, b"nine"), one(2, Stage::Pixel, b"two"), one(2, Stage::Quad, b"two, masked")] {
            pack.put(m.hash, &m).unwrap();
        }
        let out = at.0.join("render.pack");
        pack.finish(&out).unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let rows = bytes[HEAD as usize..].as_chunks::<{ ENTRY as usize }>().0[..3].iter().map(|r| Entry::read(r).unwrap()).collect::<Vec<_>>();
        assert_eq!(rows.iter().map(|r| (r.0.0, r.0.1)).collect::<Vec<_>>(), [(2, Stage::Quad), (2, Stage::Pixel), (9, Stage::Mesh)]);
        let of = |e: &Entry| bytes[(e.at + u64::from(e.bindings)) as usize..][..e.code as usize].to_vec();
        assert_eq!(rows.iter().map(|r| of(&r.1)).collect::<Vec<_>>(), [&b"two, masked"[..], b"two", b"nine"]);
    }

    /// All of ours name structures that can be read, and say what they bind.
    #[test]
    fn our_own_programs_are_whole() {
        assert_eq!(ours::faults(), Vec::<String>::new());
    }
}
