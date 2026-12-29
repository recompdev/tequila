//! The engine's samplers (`docs/PC_RENDER.md`, "The device").
//!
//! It describes one in the console's words, which name the fields of the card there, and has 16 bytes for it, into which a description of the PC's
//! does not fit. So what is written there is a number: which one of those made so far it is. What the player has added to the level it reads
//! ([`super::mip_bias`]) goes by how much is drawn for the screen, so it is added when the card is told of the sampler, and again when that changes.
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

use larp_game::settings::MIP_STABLE;
use windows::Win32::Graphics::Direct3D12::*;

use super::mip_bias::added;
use super::records::Numbers;

const TAG: u32 = u32::from_le_bytes(*b"smPC");
/// Room for as many as differ. (The engine has 128 at a time.)
const ROOM: usize = 4096;

/// A sampler's record.
pub(super) type Record = [u32; 4];
/// `D3D12_SAMPLER_DESC` as words.
pub(super) type Desc = [u32; 13];
/// That without anything added, and the engine's second number for the level.
type Said = [u32; 14];

pub(super) struct Samplers {
    numbers: Numbers<Said>,
    /// Texels an anisotropic sampler takes at least, and whether those that only mix two levels become such ones.
    finer: (u32, bool),
    /// What is added to the level they read.
    bias: fn(f32, f32) -> f32,
}

impl Samplers {
    pub(super) fn new() -> Samplers {
        Samplers { numbers: Numbers::new(ROOM), finer: finer(), bias }
    }

    /// What the engine keeps for the sampler it describes. `None`: there is no room for another one.
    pub(super) fn record(&self, described: &[u32; 27]) -> Option<Record> {
        let d = sharpened(plain(described), self.finer);
        // SAFETY: 52 bytes of numbers.
        let words = unsafe { (&raw const d).cast::<Desc>().read() };
        let mut said = [described[12]; 14];
        said[..13].copy_from_slice(&words);
        Some([TAG, self.numbers.number(&said)?.into(), 0, 0])
    }

    /// What a record says, with what is to be added now.
    pub(super) fn read(&self, r: &Record) -> Option<D3D12_SAMPLER_DESC> {
        let said = (r[0] == TAG).then(|| self.numbers.at(r[1] as usize)).flatten()?;
        // SAFETY: the 52 bytes of a description, as they were put there.
        let d = unsafe { (&raw const *said).cast::<D3D12_SAMPLER_DESC>().read() };
        Some(moved(d, (self.bias)(d.MipLODBias, f32::from_bits(said[13]))))
    }
}

/// `LARP_ANISO`: 16 texels unless it says otherwise (0: as the engine wants it, which is one; so does Tequila's `LARP_ANISO_16=0`). `LARP_ANISO_ALL=0`:
/// only samplers already asking for anisotropy. Darner 261a761 (GPL-3.0-or-later).
fn finer() -> (u32, bool) {
    static SAID: OnceLock<(u32, bool)> = OnceLock::new();
    *SAID.get_or_init(|| filtering(|name| std::env::var(name).ok()))
}

fn filtering(var: impl Fn(&str) -> Option<String>) -> (u32, bool) {
    let own = var("LARP_ANISO_16").is_some_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "0" | "off" | "false" | "no"));
    let texels = var("LARP_ANISO").and_then(|v| v.trim().parse::<u32>().ok()).map_or(if own { 0 } else { 16 }, |n| n.min(16));
    (texels, var("LARP_ANISO_ALL").is_none_or(|v| v.trim() != "0"))
}

/// What the player wants added to the level of every sampler of surfaces, the bits of it ([`larp_game::settings::Target::MipBias`]).
static BIAS: AtomicU32 = AtomicU32::new((MIP_STABLE as f32).to_bits());

/// Counts from the next frame on ([`goes_by`]).
pub(crate) fn set_bias(bias: Option<f64>) {
    BIAS.store((bias.unwrap_or(MIP_STABLE) as f32).to_bits(), Relaxed);
}

/// What it goes by now: where this changes, what the card was told is out of date.
pub(super) fn goes_by() -> (u32, u32, bool) {
    (BIAS.load(Relaxed), super::upscaler::drawn_part().map_or(0, f32::to_bits), rays())
}

/// Whether the player has Ray Reconstruction. (Not whether it rests just now: the samplers would change back and forth with it.)
fn rays() -> bool {
    super::upscaler::who() == super::upscaler::Who::Dlss && super::rr::enabled()
}

/// For a sampler with these two numbers of the engine's.
fn bias(own: f32, second: f32) -> f32 {
    let (wanted, part) = (f32::from_bits(BIAS.load(Relaxed)), super::upscaler::drawn_part());
    static SAID: AtomicU32 = AtomicU32::new(u32::MAX);
    static OPT: OnceLock<bool> = OnceLock::new();
    let most = added(wanted, part, 0.0, 0.0, false);
    let bits = most.to_bits();
    if (!*OPT.get_or_init(|| super::dlss_inputs::says("LARP_PC_SAMPLERS_OPT")) || SAID.load(Relaxed) != bits) && SAID.swap(bits, Relaxed) != bits {
        tracing::info!("PC renderer: {most:+.3} is added to the level of most textures (part of the output that is drawn: {part:?})");
    }
    added(wanted, part, own, second, rays())
}

/// Whether it reads a picture to be looked at. (Not where it compares, or takes the least or greatest, or reads one level alone: those are for
/// calculations. The filter alone says that it compares; how it would is there in others too, unused.)
fn looks(d: &D3D12_SAMPLER_DESC) -> bool {
    d.Filter.0 >> 7 == 0 && d.MinLOD < d.MaxLOD
}

/// With `bias` added to the level it reads, if it [`looks`] and mixes texels. (From Darner's `mip_bias.rs`, GPL-3.0-or-later.)
fn moved(mut d: D3D12_SAMPLER_DESC, bias: f32) -> D3D12_SAMPLER_DESC {
    if bias != 0.0 && looks(&d) && d.Filter.0 & 0x54 != 0 {
        d.MipLODBias = (d.MipLODBias + bias).clamp(D3D12_MIP_LOD_BIAS_MIN, D3D12_MIP_LOD_BIAS_MAX);
    }
    d
}

/// The engine's description as the PC has it. Its words: flags; how it mixes texels when it magnifies and when it shrinks (0 not, 1 four of them,
/// 2 and 3 the same with several samples), levels (0: there is only the first, 1 not, 2 two of them) and depth; what it makes of the texels (0 their mix,
/// 1 the least, 2 the greatest); how it goes on past the edges, three words; the least and the greatest level and what is added to it (decimals);
/// another such; samples; two words on those; the comparison; the colour past the edges, four words; the rest is the console's.
fn plain(w: &[u32; 27]) -> D3D12_SAMPLER_DESC {
    const COMPARES: std::ops::RangeInclusive<u32> = 2..=7;
    let number = |i: usize| f32::from_bits(w[i]);
    let mixes = |f: u32| u32::from(f == 1 || f == 3);
    let several = w[1] >= 2 || w[2] >= 2;
    // (There the instruction says that it compares, and the sampler only how. Here a sampler that compares is another one.)
    let makes = match w[5] {
        1 => 2,
        2 => 3,
        _ => u32::from(COMPARES.contains(&w[16])),
    };
    let filter = if several { 0x55 } else { mixes(w[2]) << 4 | mixes(w[1]) << 2 | u32::from(w[3] == 2) };
    let past = |i: usize| D3D12_TEXTURE_ADDRESS_MODE(w[i] as i32);
    D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER((makes << 7 | filter) as i32),
        AddressU: past(6),
        AddressV: past(7),
        AddressW: past(8),
        MipLODBias: number(11),
        MaxAnisotropy: if several { w[13].clamp(1, 16) } else { 1 },
        ComparisonFunc: D3D12_COMPARISON_FUNC(w[16].max(1) as i32),
        BorderColor: [17, 18, 19, 20].map(number),
        MinLOD: number(9),
        MaxLOD: number(if w[3] == 0 { 9 } else { 10 }),
    }
}

/// The picture setting of every game on the PC: surfaces seen at a slant are read with up to `texels` samples, by those that [look][looks].
fn sharpened(mut d: D3D12_SAMPLER_DESC, (texels, all): (u32, bool)) -> D3D12_SAMPLER_DESC {
    let filter = d.Filter.0;
    let (several, two_levels) = (filter & 0x40 != 0, filter & 0x15 == 0x15);
    if texels >= 2 && looks(&d) && (several || two_levels && all) {
        d.Filter = D3D12_FILTER_ANISOTROPIC;
        d.MaxAnisotropy = d.MaxAnisotropy.max(texels).min(16);
    }
    d
}

#[cfg(test)]
mod tests {
    use super::*;

    fn described(filters: [u32; 3], makes: u32, compares: u32) -> [u32; 27] {
        let mut w = [0; 27];
        w[1..4].copy_from_slice(&filters);
        (w[5], w[16]) = (makes, compares);
        w[6..9].copy_from_slice(&[1, 2, 3]);
        (w[9], w[10], w[11], w[13]) = (0, 8f32.to_bits(), (-0.5f32).to_bits(), 1);
        w[17..21].copy_from_slice(&[1f32, 0.5, 0.25, 1.0].map(f32::to_bits));
        w
    }

    #[test]
    fn a_sampler_is_the_same_on_the_pc() {
        let filter = |filters, makes, compares| plain(&described(filters, makes, compares)).Filter;
        assert_eq!(filter([0, 0, 1], 0, 0), D3D12_FILTER_MIN_MAG_MIP_POINT);
        assert_eq!(filter([1, 1, 2], 0, 0), D3D12_FILTER_MIN_MAG_MIP_LINEAR);
        assert_eq!(filter([1, 0, 1], 0, 0), D3D12_FILTER_MIN_POINT_MAG_LINEAR_MIP_POINT);
        assert_eq!(filter([1, 1, 1], 0, 4), D3D12_FILTER_COMPARISON_MIN_MAG_LINEAR_MIP_POINT);
        assert_eq!(filter([1, 1, 1], 0, 8), D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT, "always is no comparison");
        assert_eq!(filter([1, 1, 2], 1, 0), D3D12_FILTER_MINIMUM_MIN_MAG_MIP_LINEAR);
        assert_eq!(filter([0, 0, 1], 2, 0), D3D12_FILTER_MAXIMUM_MIN_MAG_MIP_POINT);
        assert_eq!(filter([3, 3, 2], 0, 0), D3D12_FILTER_ANISOTROPIC);
        let d = plain(&described([3, 3, 2], 0, 0));
        assert_eq!((d.AddressU.0, d.AddressV.0, d.AddressW.0, d.MaxAnisotropy, d.ComparisonFunc.0), (1, 2, 3, 1, 1));
        assert_eq!((d.MipLODBias, d.MinLOD, d.MaxLOD, d.BorderColor), (-0.5, 0.0, 8.0, [1.0, 0.5, 0.25, 1.0]));
        assert_eq!(plain(&described([1, 1, 0], 0, 0)).MaxLOD, 0.0, "only the first level");
    }

    #[test]
    fn slanted_surfaces_are_read_with_more_texels() {
        let of = |filters, makes, compares, finer| {
            let d = sharpened(plain(&described(filters, makes, compares)), finer);
            (d.Filter, d.MaxAnisotropy)
        };
        let defaults = filtering(|_| None);
        assert_eq!(of([1, 1, 2], 0, 0, defaults), (D3D12_FILTER_ANISOTROPIC, 16));
        assert_eq!(filtering(|k| (k == "LARP_ANISO_ALL").then(|| "0".into())), (16, false));
        assert_eq!(filtering(|k| (k == "LARP_ANISO_16").then(|| "off".into())), (0, true));
        assert_eq!(filtering(|k| (k == "LARP_ANISO").then(|| "0".into())), (0, true));
        assert_eq!(of([3, 3, 2], 0, 0, (16, false)), (D3D12_FILTER_ANISOTROPIC, 16));
        assert_eq!(of([3, 3, 2], 0, 0, (0, false)), (D3D12_FILTER_ANISOTROPIC, 1));
        assert_eq!(of([1, 1, 2], 0, 0, (16, false)), (D3D12_FILTER_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!(of([1, 1, 2], 0, 0, (8, true)), (D3D12_FILTER_ANISOTROPIC, 8));
        assert_eq!(of([1, 1, 2], 0, 4, (8, true)), (D3D12_FILTER_COMPARISON_MIN_MAG_MIP_LINEAR, 1));
        assert_eq!(of([3, 3, 2], 2, 0, (8, true)), (D3D12_FILTER_MAXIMUM_ANISOTROPIC, 1));
        assert_eq!(of([3, 3, 0], 0, 0, (8, true)), (D3D12_FILTER_ANISOTROPIC, 1), "one level");
    }

    #[test]
    fn surfaces_are_read_finer_or_coarser() {
        let of = |filters, makes, compares, by| moved(plain(&described(filters, makes, compares)), by).MipLODBias;
        assert_eq!(of([1, 1, 2], 0, 0, -1.0), -1.5, "on top of the engine's own");
        assert_eq!(of([3, 3, 2], 0, 0, -20.0), D3D12_MIP_LOD_BIAS_MIN);
        for kept in [of([1, 1, 2], 0, 4, -1.0), of([1, 1, 2], 1, 0, -1.0), of([1, 1, 0], 0, 0, -1.0), of([0, 0, 2], 0, 0, -1.0), of([1, 1, 2], 0, 0, 0.0)] {
            assert_eq!(kept, -0.5);
        }
    }

    #[test]
    fn a_record_says_which_sampler_it_is() {
        let all = Samplers { numbers: Numbers::new(2), finer: (16, false), bias: |_, _| 0.0 };
        let (a, b) = (described([1, 1, 2], 0, 0), described([0, 0, 1], 0, 0));
        let (first, second) = (all.record(&a).unwrap(), all.record(&b).unwrap());
        assert_ne!(first, second);
        assert_eq!(all.record(&a), Some(first));
        let d = all.read(&second).unwrap();
        assert_eq!((d.Filter, d.MaxLOD), (D3D12_FILTER_MIN_MAG_MIP_POINT, 8.0));
        assert!(all.record(&described([3, 3, 2], 0, 0)).is_none(), "there is no room");
        // The same record says something else when more is to be added.
        let finer = Samplers { bias: |own, second| own + second - 1.0, ..all };
        assert_eq!(finer.read(&first).unwrap().MipLODBias, -2.0);
        let all = finer;
        assert!(all.read(&[0; 4]).is_none() && all.read(&[TAG, 7, 0, 0]).is_none());
    }
}
