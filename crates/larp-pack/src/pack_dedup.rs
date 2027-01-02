//! What a pack is made of besides the game's files, by the switches in the environment: whether the packed forms of [`super::PACKED`] are in it, and
//! which backend writes the code.
//!
//! * `LARP_MESH_PACK=1` (`on`, `true`, `all`): the pack has the packed forms. Otherwise the renderer never asks for one (`render/meshtrim.rs`), so none
//!   is made: of a game with 13,883 of them that is about half a gigabyte, and a second translation of each. A pack from before that has them is used on.
//! * `LARP_PACK_SSA=1`: programs come from another backend where one is built in ([`offer`]) and what it makes fits. Off until it is proven.
//!
//! Each of the two that is on has words of its own in the recipe of a pack ([`How::words`]). With neither the recipe is what it was.
use std::sync::OnceLock;

use larp_shader::{Container, FourCC};

use super::{Card, handed};

/// A second backend: it makes the PC program of a console container in the terms of the translation, which stands beside it: the same words, views and
/// root signature. What it leaves or cannot do is an error, and the translation runs.
pub struct Ssa {
    /// In the recipe: another one for every change of what comes out.
    pub version: &'static str,
    /// The container of a program, and whether a pixel program is wanted with the quad mask. Gives back a signed DXIL container.
    pub translate: fn(&[u8], bool) -> Result<Vec<u8>, String>,
}

static OFFERED: OnceLock<&'static Ssa> = OnceLock::new();

/// Builds the second backend in, for the whole process and before anything asks for a [`super::recipe`]. False: there is one already.
pub fn offer(ssa: &'static Ssa) -> bool {
    OFFERED.set(ssa).is_ok()
}

/// How a pack is made.
#[derive(Clone, Copy, Default)]
pub(crate) struct How {
    /// With the packed forms.
    pub packed: bool,
    /// By the second backend, where that can.
    pub ssa: Option<&'static Ssa>,
}

impl How {
    /// By the environment.
    pub fn now(card: Card) -> Self {
        let of = |name: &str| std::env::var(name).ok();
        Self::of(card, of("LARP_MESH_PACK").as_deref(), of("LARP_PACK_SSA").as_deref(), OFFERED.get().copied())
    }

    /// (Only NVIDIA's packs ever have packed forms. A backend that is asked for and not there is none: its name may not stand on what the other made.)
    pub fn of(card: Card, mesh_pack: Option<&str>, ssa: Option<&str>, offered: Option<&'static Ssa>) -> Self {
        Self { packed: card.nvidia && says_packed(mesh_pack), ssa: offered.filter(|_| says_ssa(ssa)) }
    }

    /// What the recipe has of it, nothing where a pack is made as a rule.
    pub fn words(&self) -> Vec<String> {
        let packed = self.packed.then(|| "packed mesh and pixel forms 1".to_owned());
        packed.into_iter().chain(self.ssa.map(|ssa| format!("ssa backend 1: {}", ssa.version))).collect()
    }
}

/// Whether somebody asks for a backend that is not built in.
pub(crate) fn asks_in_vain() -> bool {
    OFFERED.get().is_none() && says_ssa(std::env::var("LARP_PACK_SSA").ok().as_deref())
}

/// The words the renderer takes for `LARP_MESH_PACK` (`render/meshtrim.rs`, `asked_pack`): both have to agree.
fn says_packed(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true", "all"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

fn says_ssa(value: Option<&str>) -> bool {
    value.is_some_and(|v| ["1", "on", "true", "yes"].iter().any(|on| v.trim().eq_ignore_ascii_case(on)))
}

/// What the second backend makes of `container`, if it can stand in the place of `translation`: whole, with the same values in front and behind, and
/// binding nothing that one does not.
pub(crate) fn by_ssa(ssa: &Ssa, container: &[u8], quad: bool, translation: &[u8]) -> Result<Vec<u8>, String> {
    let code = super::guarded(|| (ssa.translate)(container, quad))?;
    if code.get(4..20).is_none_or(|sum| sum.iter().all(|&b| b == 0)) {
        return Err("it is not signed".into());
    }
    if handed::signatures(&code)? != handed::signatures(translation)? {
        return Err("it hands on or takes other values".into());
    }
    let there = binds(translation)?;
    if binds(&code)?.iter().any(|one| !there.contains(one)) {
        return Err("it binds something the translation does not".into());
    }
    Ok(code)
}

/// The resources a program says it binds: kind, space, first and last register of each (`PSV0`).
fn binds(code: &[u8]) -> Result<Vec<[u8; 16]>, String> {
    let c = Container::parse(code).map_err(|e| e.to_string())?;
    let psv = c.part(FourCC::PSV0).ok_or("it does not say what it binds")?.data;
    let short = "its list of what it binds is cut short";
    let word = |at: usize| psv.get(at..).and_then(|b| b.first_chunk()).map(|b| u32::from_le_bytes(*b) as usize).ok_or(short);
    let at = word(0)?.checked_add(4).ok_or(short)?;
    let count = word(at)?;
    if count == 0 {
        return Ok(Vec::new());
    }
    let size = word(at + 4)?;
    if size < 16 {
        return Err(short.into());
    }
    let rows = psv.get(at + 8..).and_then(|rows| rows.get(..count.checked_mul(size)?)).ok_or(short)?;
    Ok(rows.chunks_exact(size).filter_map(|row| row.first_chunk().copied()).collect())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::handed::tests::{part, parts};
    use super::*;

    const NVIDIA: Card = Card { nvidia: true, amd: false, lanes: 32, half: true, blackwell: false, rdna2: false, rx_9000: false, wine: false, no_rays: false };

    /// A signed container that takes a value `name` and binds `registers`.
    fn code(name: &str, registers: &[u32]) -> Vec<u8> {
        let mut psv = [0u32, registers.len() as u32].map(u32::to_le_bytes).concat();
        if !registers.is_empty() {
            psv.extend(16u32.to_le_bytes());
            registers.iter().for_each(|&r| psv.extend([1, 0, r, r].map(u32::to_le_bytes).concat()));
        }
        let taken = part(&[(name, 0, 0, 0, 15, 0)]);
        let mut code = parts(&[(b"ISG1", &taken), (b"PSV0", &psv), (b"DXIL", &[0; 4])]);
        code[4..20].fill(registers.len() as u8 + 1);
        code
    }

    pub(crate) static FITS: Ssa = Ssa { version: "test", translate: |_, _| Ok(code("COLOR", &[3])) };

    #[test]
    fn packed_forms_are_made_only_for_whoever_asks() {
        let packed = |card, value| How::of(card, value, None, None).packed;
        for value in [None, Some(""), Some("0"), Some("off"), Some("false"), Some("2"), Some("yes")] {
            assert!(!packed(NVIDIA, value), "{value:?}");
        }
        for value in ["1", " On ", "TRUE", "all"] {
            assert!(packed(NVIDIA, Some(value)), "{value}");
            assert!(!packed(Card { nvidia: false, amd: true, ..NVIDIA }, Some(value)), "{value}");
        }
    }

    #[test]
    fn the_other_backend_wants_a_word_and_to_be_there() {
        for value in [None, Some(""), Some("0"), Some("off"), Some("2")] {
            assert!(How::of(NVIDIA, None, value, Some(&FITS)).ssa.is_none(), "{value:?}");
        }
        assert!(How::of(NVIDIA, None, Some("1"), Some(&FITS)).ssa.is_some());
        assert!(How::of(NVIDIA, None, Some("1"), None).ssa.is_none());
    }

    #[test]
    fn every_way_to_make_a_pack_has_its_own_words() {
        static OTHER: Ssa = Ssa { version: "another", ..FITS };
        let words = |packed, ssa| How { packed, ssa }.words();
        let all = [words(false, None), words(true, None), words(false, Some(&FITS)), words(true, Some(&FITS)), words(false, Some(&OTHER))];
        assert!(all[0].is_empty(), "packs made as a rule are used on");
        for (i, one) in all.iter().enumerate() {
            assert!(all[..i].iter().all(|before| before != one), "{one:?}");
        }
    }

    #[test]
    fn what_does_not_fit_is_left_to_the_translation() {
        let translation = code("COLOR", &[2, 3]);
        assert_eq!(by_ssa(&FITS, b"", false, &translation), Ok(code("COLOR", &[3])));
        for (translate, why) in [
            (FITS.translate, None),
            (|_: &[u8], _| Ok(code("NORMAL", &[3])), Some("other values")),
            (|_: &[u8], _| Ok(code("COLOR", &[3, 4])), Some("binds something")),
            (|_: &[u8], _| Ok(vec![0; 40]), Some("not signed")),
            (|_: &[u8], _| Err("no".into()), Some("no")),
            (|_: &[u8], _| panic!("a fault of it"), Some("a fault of it")),
        ] as [(fn(&[u8], bool) -> Result<Vec<u8>, String>, Option<&str>); 6]
        {
            let said = by_ssa(&Ssa { version: "", translate }, b"", false, &translation).err();
            assert_eq!(said.is_some(), why.is_some());
            assert!(said.unwrap_or_default().contains(why.unwrap_or_default()));
        }
        // A list of resources that is cut short is no list.
        let mut cut = code("COLOR", &[3]);
        let at = cut.windows(4).position(|w| w == b"PSV0").unwrap();
        cut[at + 8 + 4] = 200;
        assert!(binds(&cut).is_err());
    }
}
