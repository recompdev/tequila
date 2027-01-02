//! The programs we wrote ourselves (`shaders/replace`), compiled when this was built. One binds what the translation of the game's program
//! binds, and what the files beside it name: structures for rays (`.views`), constants (`.cbvs`), raw buffers (`.srvs`), views in tables
//! (`.tsrvs`, `.tuavs`). For a program that does not translate, what it binds is made from the game's own layout and an `.interface` file.
//! The rules are those of the classic version (`larp-gpu`, `shader_replace.rs`; `shaders/replace/README.md` has the files): the same program
//! runs in both.
//!
//! Those of `shaders/native` ([`Native`]) are written for the native version alone: they read the translation's own words and go in its place as it is.
use std::collections::{BTreeMap, BTreeSet};

use larp_shader::emit::sites::{RTAS_VIEWS, SLOT_POOL, SLOT_RTAS, USER_RTAS};
use larp_shader::emit::{
    self, EVERY_ENTRY, HostShader, PROMOTED_CBV_BASE, PROMOTED_SRV_BASE, SLOT_SHIFTS, SLOT_STRIDES, SLOT_TABLES, StaticSampler, USER_GROUP_BASE,
    USER_PROMOTED_SRV_SHIFTS, UserData,
};
use larp_shader::{HwStage, NativeProgram, ResourceType, RootType};

use crate::{bindings, handed};

include!(concat!(env!("OUT_DIR"), "/ours.rs"));

pub(crate) struct Ours {
    pub(crate) hash: u64,
    pub(crate) stage: &'static str,
    code: &'static [u8],
    no_rays: Option<&'static [u8]>,
    views: Option<&'static str>,
    interface: Option<&'static str>,
    cbvs: Option<&'static str>,
    srvs: Option<&'static str>,
    tsrvs: Option<&'static str>,
    tuavs: Option<&'static str>,
}

/// A program of ours that stands in the very bindings of the translation and hands on what that does, value for value (`shaders/native`). The pack has
/// both, and the renderer has a switch for them.
pub(crate) struct Native {
    pub(crate) hash: u64,
    stage: &'static str,
    /// The [`binds`] of the translation it was written for, from its source: with other bindings its registers would be other views.
    binds: &'static str,
    code: &'static [u8],
    /// The version that hands its 16-bit values on two to a dword.
    packed: &'static [u8],
}

/// A digest of a program's binding data, for the source of one of ours that stands in it.
pub(crate) fn binds(bindings: &[u8]) -> String {
    blake3::hash(bindings).to_hex()[..16].to_owned()
}

/// Ours in the terms of the translation of program `hash`, if there is one that this card's pack takes. (Written and measured for NVIDIA's cards;
/// elsewhere the translation runs.)
pub(crate) fn native(hash: u64, stage: HwStage) -> Option<&'static Native> {
    NATIVE.iter().find(|o| o.hash == hash && o.stage == name(stage) && emit::host_nvidia())
}

impl Native {
    /// Its code for the place of `translation`, the packed form or the usual one, which has these `bindings`.
    pub(crate) fn code_for(&self, translation: &[u8], bindings: &[u8], packed: bool) -> Result<&'static [u8], String> {
        let code = if packed { self.packed } else { self.code };
        let there = binds(bindings);
        if there != self.binds {
            return Err(format!("it was written for bindings {}, and the translation has {there}", self.binds));
        }
        let (own, title) = (handed::interface(code)?, handed::interface(translation)?);
        if own != title {
            let other = own.iter().zip(&title).find(|(own, title)| own != title);
            return Err(other.map_or_else(|| format!("it hands on {} values, the translation {}", own.len() - 1, title.len() - 1), |(own, title)| format!("it hands on {own}, the translation {title}")));
        }
        let title = bindings::declared(translation)?;
        match bindings::declared(code)?.iter().find(|own| !title.iter().any(|t| t.has(own))) {
            Some(own) => Err(format!("it binds {own}, which the translation does not")),
            None if !waves(code) => Err("it wants wider waves than the card has".to_owned()),
            None => Ok(code),
        }
    }
}

/// Whether ours for program `hash` stays out, with the rules of the programs `off` turned off.
fn stays_out(hash: u64, off: &[u64]) -> bool {
    [FACE_RIG, CUT_TO_WHOLE].contains(&hash) || off.contains(&hash)
}

/// Runs on AMD's cards under Wine alone, with 64 lanes (`shader_replace.rs`, `FACE_RIG`): never here.
const FACE_RIG: u64 = 0x0aa7_9340_9479_4dbf;
/// Written and measured for NVIDIA's cards; elsewhere the translation runs (`WAVE7_NVIDIA` there).
const NVIDIA_ALONE: u64 = 0x5772_4872_8544_d74b;
/// Faulty: it keeps the surface's colour, the depth and more in whole numbers (`uint v42 = v41.x`), so tiles of 16 x 16 pixels come out dark. The
/// title's own runs until it is put right.
const CUT_TO_WHOLE: u64 = 0x7e39_ed4b_9938_3eeb;

fn name(stage: HwStage) -> &'static str {
    match stage {
        HwStage::Vs => "vertex",
        HwStage::Ps => "pixel",
        HwStage::Ms => "mesh",
        HwStage::Cs => "compute",
        _ => "",
    }
}

/// Ours for program `hash`, if there is one that this card's pack takes.
pub(crate) fn of(hash: u64, stage: HwStage) -> Option<&'static Ours> {
    OURS.iter().find(|o| o.hash == hash && o.stage == name(stage) && o.allowed())
}

// Darner f45d664 (GPL-3.0-or-later). A non-DXR card needs the miss-only form even
// where the normal pack prefers the translation. All 64 ray sites are compute replacements.
pub(crate) fn without_rays(hash: u64) -> Option<Ours> {
    let own = OURS.iter().find(|o| o.hash == hash && o.stage == "compute")?;
    Some(Ours { code: own.no_rays?, views: None, ..*own })
}

/// The version of our pixel program `hash` that takes its 16-bit values two to a dword (`shaders/replace/packed_halves.hlsli`). It binds what the other does.
pub(crate) fn packed(hash: u64) -> Option<Ours> {
    let code = PACKED.iter().find(|p| p.0 == hash)?.1;
    of(hash, HwStage::Ps).map(|o| Ours { code, ..*o })
}

/// The version of program `hash` that hands Ray Reconstruction its shadows raw (`shaders/replace/raw`).
/// Beside it stands what stands beside ours for that program, if there is one; if not, it binds what the translation does.
pub(crate) fn raw(hash: u64) -> Option<Ours> {
    let code = RAW.iter().find(|r| r.0 == hash)?.1;
    let none = Ours { hash, stage: "compute", code, no_rays: None, views: None, interface: None, cbvs: None, srvs: None, tsrvs: None, tuavs: None };
    let own = OURS.iter().find(|o| o.hash == hash && o.stage == "compute").map_or(none, |o| Ours { code, ..*o });
    own.allowed().then_some(own)
}

/// A digest of each of ours, with what it binds and its raw version, by the program it stands for. `no_rays`: with the version for a card without rays,
/// which no other's pack holds.
pub(crate) fn digests(no_rays: bool) -> BTreeMap<u64, [u8; 32]> {
    let mut all = BTreeMap::<u64, blake3::Hasher>::new();
    let mut part = |hash: u64, b: &[u8]| {
        all.entry(hash).or_default().update(&(b.len() as u64).to_le_bytes()).update(b);
    };
    for o in OURS {
        part(o.hash, o.stage.as_bytes());
        part(o.hash, o.code);
        if let Some(code) = o.no_rays.filter(|_| no_rays) {
            part(o.hash, code);
        }
        [o.views, o.interface, o.cbvs, o.srvs, o.tsrvs, o.tuavs].into_iter().for_each(|t| part(o.hash, t.unwrap_or_default().as_bytes()));
    }
    for (hash, code) in RAW.iter().chain(PACKED) {
        part(*hash, code);
    }
    for o in NATIVE {
        [o.stage.as_bytes(), o.binds.as_bytes(), o.code, o.packed].into_iter().for_each(|b| part(o.hash, b));
    }
    all.into_iter().map(|(hash, digest)| (hash, *digest.finalize().as_bytes())).collect()
}

/// Whether the card has waves as wide as `code` asks for (`PSV0`: the fewest lanes it expects).
fn waves(code: &[u8]) -> bool {
    let fewest = || {
        let c = larp_shader::Container::parse(code).ok()?;
        let psv = c.part(larp_shader::FourCC::PSV0)?.data;
        Some(u32::from_le_bytes(psv.get(20..24)?.try_into().ok()?))
    };
    fewest().is_none_or(|n| n <= emit::host_max_wave())
}

/// The lines of a file without what is said in them.
fn lines(text: Option<&str>) -> impl Iterator<Item = Vec<&str>> {
    text.unwrap_or_default().lines().map(|l| l.split('#').next().unwrap_or_default().split_whitespace().collect::<Vec<_>>()).filter(|w| !w.is_empty())
}

fn number<T: std::str::FromStr>(word: &str) -> Result<T, String> {
    word.parse().map_err(|_| format!("`{word}` is no number"))
}

/// A view's shape by its name in `.tsrvs` and `.tuavs`: DXIL's kind of resource, with bit 7 for whole numbers.
fn shape(word: &str) -> Result<u8, String> {
    let kind = |w: &str| {
        Some(match w {
            "raw" => 11,
            "buf" => 10,
            "tex1d" => 1,
            "tex2d" => 2,
            "tex3d" => 4,
            "texcube" => 5,
            "tex1darray" => 6,
            "tex2darray" => 7,
            _ => return None,
        })
    };
    kind(word).or_else(|| Some(kind(word.strip_suffix('u')?)? | 0x80)).ok_or_else(|| format!("`{word}` is no shape of a view"))
}

/// What the files beside a program say it binds beyond, or in the place of, what the translation does.
#[derive(Default)]
struct Named {
    /// (k, root parameter, word in the table, whether it looks up triangles)
    structures: Vec<(u8, u8, u32, bool)>,
    cbvs: Vec<(u8, u8, u32)>,
    srvs: Vec<(u8, u8, u32, u32)>,
    tsrvs: Vec<(u8, u8, u32, u8)>,
    tuavs: Vec<(u8, u8, u32, u8)>,
    /// The word with the raw views' shifts.
    shifts: Option<u32>,
}

impl Ours {
    fn allowed(&self) -> bool {
        !stays_out(self.hash, &emit::switched_off()) && (self.hash != NVIDIA_ALONE || emit::host_nvidia()) && waves(self.code) && {
            let promoted = [self.cbvs, self.srvs, self.tsrvs, self.tuavs].iter().any(Option::is_some);
            !promoted || emit::promote_bindings_enabled()
        }
    }

    fn named(&self) -> Result<Named, String> {
        let mut out = Named::default();
        for line in lines(self.views) {
            let (words, places) = match &line[..] {
                // (Structures it picks from the heap itself: the renderer has them all there.)
                ["heap"] => continue,
                [k, slot, dword] => ([k, slot, dword], false),
                [k, slot, dword, "positions"] => ([k, slot, dword], true),
                _ => return Err(format!("a line of structures: {line:?}")),
            };
            let (k, slot, dword) = (number::<u8>(words[0])?, number(words[1])?, number::<u32>(words[2])?);
            if k >= RTAS_VIEWS || dword % 8 != 0 {
                return Err(format!("a structure at {line:?}"));
            }
            out.structures.push((k, slot, dword, places));
        }
        for line in lines(self.cbvs) {
            let [b, slot, entry] = line[..] else { return Err(format!("a line of constants: {line:?}")) };
            out.cbvs.push((number(b)?, number(slot)?, number(entry)?));
        }
        let mut shift = |word: &str| -> Result<(), String> {
            let at = number(word)?;
            if out.shifts.replace(at).is_some_and(|before| before != at) { Err("two words for the shifts".to_owned()) } else { Ok(()) }
        };
        for line in lines(self.srvs) {
            match line[..] {
                ["shift", at] => shift(at)?,
                [t, slot, entry, end] => out.srvs.push((number(t)?, number(slot)?, number(entry)?, number(end)?)),
                _ => return Err(format!("a line of raw buffers: {line:?}")),
            }
        }
        for (text, rows) in [(self.tsrvs, &mut out.tsrvs), (self.tuavs, &mut out.tuavs)] {
            for line in lines(text) {
                match line[..] {
                    ["shift", at] => shift(at)?,
                    [register, slot, entry, kind] => rows.push((number(register)?, number(slot)?, number(entry)?, shape(kind)?)),
                    _ => return Err(format!("a line of views: {line:?}")),
                }
            }
        }
        // (The reader wants the views by rising register; which has which says the row.)
        out.tsrvs.sort_unstable();
        out.tuavs.sort_unstable();
        if out.cbvs.iter().any(|c| c.0 < PROMOTED_CBV_BASE) || out.srvs.iter().any(|t| !(PROMOTED_SRV_BASE..SLOT_RTAS).contains(&t.0)) {
            return Err("a register of the game's own".to_owned());
        }
        Ok(out)
    }

    /// `host`, the translation, with our code in the place of its own. (`shader_replace.rs`, `apply`, step by step.)
    pub(crate) fn put_into(&self, mut host: HostShader) -> Result<HostShader, String> {
        let named = self.named()?;
        for &(k, slot, dword, places) in &named.structures {
            let root = RootType::Other(USER_RTAS + u32::from(k));
            match host.user_data.iter().find(|u| u.root == root) {
                Some(u) if (u.slot, u.dword) != (slot, dword) => return Err(format!("structure {k} is another one in the translation")),
                Some(_) => {}
                None => {
                    let index = host.user_data.iter().map(|u| u.index + 1).max().unwrap_or(0);
                    host.user_data.push(UserData { index, slot, root, dword });
                }
            }
            let mut add = |list: fn(&mut HostShader) -> &mut Vec<u8>, slot: u8| {
                if !list(&mut host).contains(&slot) {
                    list(&mut host).push(slot);
                }
            };
            add(|h| &mut h.root_srvs, SLOT_RTAS + k);
            if places {
                add(|h| &mut h.root_uavs, SLOT_RTAS + k);
                add(|h| &mut h.root_uavs, SLOT_POOL);
            }
        }
        // Ours read their views through the tables' lists and the list of shifts, but for those the files name.
        host.root_cbvs.retain(|&r| r < PROMOTED_CBV_BASE);
        host.root_srvs.retain(|&r| !(PROMOTED_SRV_BASE..SLOT_RTAS).contains(&r));
        host.user_data.retain(|u| u.root != RootType::Other(USER_PROMOTED_SRV_SHIFTS));
        host.promoted_samplers.clear();
        host.packed_shifts = false;
        host.root_cbvs.extend(named.cbvs.iter().map(|c| c.0));
        host.root_srvs.extend(named.srvs.iter().map(|t| t.0));
        for slot in [SLOT_TABLES, SLOT_SHIFTS] {
            if !host.root_srvs.contains(&slot) {
                host.root_srvs.push(slot);
            }
        }
        let raw = |rows: &[(u8, u8, u32, u8)]| rows.iter().any(|v| v.3 & 0x7f == 11);
        if !named.srvs.is_empty() || raw(&named.tsrvs) || raw(&named.tuavs) {
            let index = named.shifts.ok_or("raw views, and no word for their shifts")?;
            if host.user_data.iter().any(|u| u.index == index) {
                return Err(format!("word {index} has the shifts and something of the translation"));
            }
            host.user_data.push(UserData { index, slot: 0, root: RootType::Other(USER_PROMOTED_SRV_SHIFTS), dword: 0 });
        }
        host.raw_uav_shift_base = named.tsrvs.iter().filter(|t| t.3 == 11).map(|t| t.0 + 1).max().filter(|_| raw(&named.tuavs)).unwrap_or(0);
        host.promoted_cbvs = named.cbvs;
        host.promoted_srvs = named.srvs;
        host.promoted_table_srvs = named.tsrvs;
        host.promoted_bundle = 0;
        host.promoted_table_uavs = named.tuavs;
        self.code_of(host)
    }

    /// `host` with our code, which binds no more than it has.
    fn code_of(&self, mut host: HostShader) -> Result<HostShader, String> {
        host.dxil = self.code.to_vec();
        if let Some(what) = bindings::undeclared(&host)? {
            return Err(format!("our code binds {what}, which nothing here fills"));
        }
        // (The translation's lists for walks through the game's memory are not among what it binds.)
        bindings::only_declared(&mut host)?;
        // Our code takes every entry of its tables for the number of a view, and shows none another way.
        host.half_views.clear();
        host.half_accesses = 0;
        host.lds_meetings = [0; 2];
        host.root_indexed_views.clear();
        host.constant_reads.clear();
        let tables: BTreeSet<u8> = host.user_data.iter().filter(|u| u.root == RootType::Table).map(|u| u.slot).collect();
        host.slot_views = tables.into_iter().map(|slot| (slot, EVERY_ENTRY)).collect();
        Ok(host)
    }

    /// What our code binds, for a program that does not translate. (`shader_replace.rs`, `without_translation`.)
    pub(crate) fn interface(&self, native: &NativeProgram) -> Result<HostShader, String> {
        self.interface.ok_or("nothing says what our own code binds")?;
        if larp_shader::spill::is_spilled(native) {
            return Err("its words lie in memory".to_owned());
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
                    let list = match native.used.iter().find(|u| u.slot == p.slot && u.root == p.root).map(|u| u.kind) {
                        Some(ResourceType::Cbv) => &mut host.root_cbvs,
                        Some(ResourceType::Srv) => &mut host.root_srvs,
                        Some(ResourceType::Uav) => &mut host.root_uavs,
                        kind => return Err(format!("root view {} read as {kind:?}", p.slot)),
                    };
                    if !list.contains(&p.slot) {
                        list.push(p.slot);
                    }
                }
                RootType::ImmediateSampler | RootType::ResourceHeap | RootType::SamplerHeap => {}
                RootType::Other(n) => return Err(format!("a root parameter of kind {n}")),
            }
        }
        for line in lines(self.interface) {
            match &line[..] {
                ["strides"] => host.root_srvs.push(SLOT_STRIDES),
                ["user", index, "group-base"] => {
                    let index = number(index)?;
                    if host.user_data.iter().any(|u| u.index == index) {
                        return Err(format!("word {index} twice"));
                    }
                    host.user_data.push(UserData { index, slot: 0, root: RootType::Other(USER_GROUP_BASE), dword: 0 });
                }
                ["sampler", at, a, b, c, d, compare @ ..] => {
                    if number::<usize>(at)? != host.samplers.len() {
                        return Err(format!("sampler {at} out of turn"));
                    }
                    let word = |w: &str| u32::from_str_radix(w.trim_start_matches("0x"), 16).map_err(|_| format!("`{w}` is no word of a sampler"));
                    let words = [word(a)?, word(b)?, word(c)?, word(d)?];
                    let mut s = StaticSampler::from_words(words);
                    if compare == ["compare"] {
                        s.filter |= 0x80;
                    }
                    host.samplers.push(words);
                    host.static_samplers.push(s);
                }
                _ => return Err(format!("a line of what it binds: {line:?}")),
            }
        }
        host.user_data.sort_by_key(|u| u.index);
        Ok(host)
    }
}

/// What of ours cannot be read: what it names, and what it binds but does not name.
#[cfg(test)]
pub(crate) fn faults() -> Vec<String> {
    use larp_shader::emit::{PROMOTED_TABLE_SRV_SPACE, ROOT_CBV_SPACE};

    use crate::bindings::declared;
    let mut out = Vec::new();
    for o in OURS {
        let mut say = |why: String| out.push(format!("{:016x}.{}: {why}", o.hash, o.stage));
        let (named, declared) = match (o.named(), declared(o.code)) {
            (Ok(named), Ok(declared)) => (named, declared),
            (named, declared) => {
                say(named.err().or(declared.err()).unwrap_or_default());
                continue;
            }
        };
        for d in &declared {
            for r in d.registers() {
                let named = match (d.space, d.kind) {
                    (ROOT_CBV_SPACE, 2) if r >= u32::from(PROMOTED_CBV_BASE) => named.cbvs.iter().any(|v| u32::from(v.0) == r),
                    (ROOT_CBV_SPACE, 4) if (u32::from(PROMOTED_SRV_BASE)..u32::from(SLOT_RTAS)).contains(&r) => named.srvs.iter().any(|v| u32::from(v.0) == r),
                    (PROMOTED_TABLE_SRV_SPACE, 3 | 4) => named.tsrvs.iter().any(|v| u32::from(v.0) == r),
                    (PROMOTED_TABLE_SRV_SPACE, 6 | 7) => named.tuavs.iter().any(|v| u32::from(v.0) == r),
                    _ => true,
                };
                if !named {
                    say(format!("no file says what register {r} of space {} is (kind {})", d.space, d.kind));
                }
            }
        }
    }
    if OURS.is_empty() || RAW.is_empty() {
        out.push("none are there".to_owned());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::handed::{declared, interface};

    /// (That each fits the translation the maker says when it makes a pack: nobody has the game's programs here.)
    #[test]
    fn ours_in_the_terms_of_a_translation_is_refused_where_they_differ() {
        for o in NATIVE {
            let values = |code| interface(code).unwrap().into_iter().map(|v| v.split(' ').next().unwrap().to_owned()).collect::<Vec<_>>();
            assert!(values(o.code).len() > 1 && values(o.packed) == values(o.code), "{:016x}", o.hash);
        }
        let o = &NATIVE[0];
        let (binds, packed) = (String::leak(super::binds(b"what it binds")), o.packed);
        let own = Native { binds, ..*o };
        let why = |translation: &[u8], bindings: &[u8], packed| own.code_for(translation, bindings, packed).unwrap_err();
        assert_eq!(own.code_for(o.code, b"what it binds", false), Ok(o.code));
        assert_eq!(own.code_for(packed, b"what it binds", true), Ok(packed));
        assert!(why(o.code, b"something else", false).contains("the translation has"));
        assert!(why(packed, b"what it binds", false).contains("it hands on") && why(o.code, b"what it binds", true).contains("it hands on"));
        // The first thing the translation binds is another register now.
        let mut other = o.code.to_vec();
        let psv = larp_shader::Container::parse(o.code).unwrap().part(larp_shader::FourCC::PSV0).unwrap().data;
        let first = psv.as_ptr() as usize - o.code.as_ptr() as usize + 4 + psv[0] as usize + 8;
        other[first + 8..first + 16].fill(9);
        assert!(why(&other, b"what it binds", false).starts_with("it binds register"));
    }

    #[test]
    fn ours_stay_out_with_the_rule_they_have_in_them() {
        let (water, none) = (emit::without_rules(true, false), Vec::new());
        for hash in [0x6871_d6e4_b3ac_9a10, 0x6f22_5b64_1c5b_0708] {
            assert!(OURS.iter().any(|o| o.hash == hash));
            assert!(stays_out(hash, &water) && !stays_out(hash, &none), "{hash:016x}");
        }
        assert!(stays_out(FACE_RIG, &none));
        let lines = crate::turned_off(&water);
        assert_eq!(lines.lines().filter(|l| !l.is_empty()).count(), 3);
        assert!(lines.contains("\n6871d6e4b3ac9a10 ") && crate::turned_off(&none).is_empty());
    }

    #[test]
    fn our_packed_programs_take_the_same_values_in_less_room() {
        assert!(!PACKED.is_empty() && packed(1).is_none());
        for (hash, _) in PACKED {
            let (usual, tight) = (of(*hash, HwStage::Ps).unwrap(), packed(*hash).unwrap());
            let [usual, tight] = [usual.code, tight.code].map(|code| declared(code, false).unwrap());
            // (The one more is where in the triangle the pixel is.)
            let weights = |v: &&(String, u32, u8)| v.0 != "sv_barycentrics";
            let tight: Vec<_> = tight.iter().filter(weights).collect();
            assert_eq!(usual.iter().map(|v| (&v.0, v.1)).collect::<Vec<_>>(), tight.iter().map(|v| (&v.0, v.1)).collect::<Vec<_>>(), "{hash:016x}");
            let room = |all: &mut dyn Iterator<Item = u8>| all.map(u8::count_ones).sum::<u32>();
            assert!(room(&mut tight.iter().map(|v| v.2)) < room(&mut usual.iter().map(|v| v.2)), "{hash:016x}");
        }
    }
}

// Darner f45d664 (GPL-3.0-or-later).
#[test]
fn every_tracing_replacement_has_a_version_without_ray_queries() {
    let traces = |code| {
        let dxil = larp_shader::Container::parse(code).unwrap();
        dxil.part(larp_shader::FourCC::SFI0).is_some_and(|part| {
            u64::from_le_bytes(*part.data.first_chunk().unwrap()) & 0x10_0000 != 0
        })
    };
    let mut count = 0;
    for own in OURS {
        assert_eq!(traces(own.code), own.no_rays.is_some(), "{:016x}", own.hash);
        if own.no_rays.is_some() {
            count += 1;
            let plain = without_rays(own.hash).unwrap();
            assert!(!traces(plain.code) && plain.named().unwrap().structures.is_empty());
            let usual = bindings::declared(own.code).unwrap();
            assert!(bindings::declared(plain.code).unwrap().iter().all(|d| !d.structure() && usual.iter().any(|u| u.has(d))), "{:016x}", own.hash);
        }
    }
    assert_eq!(count, 64);
}
