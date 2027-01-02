//! Variable Rate Shading, Tier 1: one rate a draw, as the engine sets it on its list. Off unless `LARP_VRS_ALLOW` asks for it and the card has it.
// The `list/shading-rate` contract is EngineHook's (GPL-3.0-or-later).
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};

use windows::Win32::Graphics::Direct3D12::*;

/// What the card can do.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Caps {
    tier1: bool,
    /// 2x4, 4x2 and 4x4 too.
    additional: bool,
}

impl Caps {
    fn of(options: &D3D12_FEATURE_DATA_D3D12_OPTIONS6) -> Caps {
        let tier1 = options.VariableShadingRateTier.0 >= D3D12_VARIABLE_SHADING_RATE_TIER_1.0;
        Caps { tier1, additional: tier1 && options.AdditionalShadingRatesSupported.as_bool() }
    }
}

/// Set only where the player asks for it.
static CAPS: OnceLock<Caps> = OnceLock::new();

/// Asks the device what it can do, if the player wants coarse shading at all. Once, before the engine has a list.
pub(super) fn probe(device: &ID3D12Device) {
    if !super::dlss_inputs::asks("LARP_VRS_ALLOW") {
        return;
    }
    let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6::default();
    // SAFETY: the structure this feature fills, with its size.
    let asked = unsafe {
        device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS6, (&raw mut options).cast(), size_of_val(&options) as u32)
    };
    let caps = if asked.is_ok() { Caps::of(&options) } else { Caps::default() };
    tracing::info!("PC renderer: variable rate shading: Tier 1 {}, additional rates {}", caps.tier1, caps.additional);
    let _ = CAPS.set(caps);
}

/// Whether the engine's shading rate is followed.
#[inline]
pub(super) fn enabled() -> bool {
    CAPS.get().is_some_and(|caps| caps.tier1)
}

/// A `D3D12_SHADING_RATE` there is. The console's numbers are the same.
fn valid_rate(rate: u32) -> bool {
    matches!(rate, 0 | 1 | 4 | 5 | 6 | 9 | 10)
}

fn supported_rate(rate: u32, additional: bool) -> bool {
    valid_rate(rate) && (additional || matches!(rate, 0 | 1 | 4 | 5))
}

/// Any other combiner is Tier 2's.
fn passthrough_combiners(combiners: [u32; 2]) -> bool {
    combiners == [D3D12_SHADING_RATE_COMBINER_PASSTHROUGH.0 as u32; 2]
}

fn accepted(rate: u32, combiners: [u32; 2], additional: bool) -> Option<u8> {
    (passthrough_combiners(combiners) && supported_rate(rate, additional)).then_some(rate as u8)
}

/// The rate a list keeps of what the engine asks for: 1x1 for what is not to be had.
pub(super) fn taken(rate: u32, combiners: [u32; 2]) -> u8 {
    static SAID: AtomicBool = AtomicBool::new(false);
    let additional = CAPS.get().is_some_and(|caps| caps.additional);
    accepted(rate, combiners, additional).unwrap_or_else(|| {
        if !SAID.swap(true, Relaxed) {
            tracing::warn!("PC renderer: shading rate {rate} with combiners {combiners:?} is not supported and stays 1x1");
        }
        D3D12_SHADING_RATE_1X1.0 as u8
    })
}

/// Sets the rate on a graphics list of ours that has `now`, if another one is wanted.
///
/// # Safety
/// The list is open, on this thread; [`enabled`], and `requested` is what [`taken`] gave.
pub(super) unsafe fn apply(list: &ID3D12GraphicsCommandList7, requested: u8, now: &mut u8) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if requested == *now {
        return;
    }
    // SAFETY: the caller's. (No combiners: both pass through.)
    unsafe { list.RSSetShadingRate(D3D12_SHADING_RATE(requested.into()), None) };
    *now = requested;
    if requested != D3D12_SHADING_RATE_1X1.0 as u8 && !SAID.swap(true, Relaxed) {
        tracing::info!("PC renderer: the engine shades coarsely (D3D12 shading rate {requested})");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATES: [D3D12_SHADING_RATE; 7] = [
        D3D12_SHADING_RATE_1X1,
        D3D12_SHADING_RATE_1X2,
        D3D12_SHADING_RATE_2X1,
        D3D12_SHADING_RATE_2X2,
        D3D12_SHADING_RATE_2X4,
        D3D12_SHADING_RATE_4X2,
        D3D12_SHADING_RATE_4X4,
    ];

    #[test]
    fn only_rates_of_direct3d_are_valid() {
        for rate in 0..=256 {
            assert_eq!(valid_rate(rate), RATES.iter().any(|r| r.0 as u32 == rate), "{rate}");
        }
        assert!(!valid_rate(u32::MAX));
    }

    #[test]
    fn coarser_rates_need_the_cards_word() {
        for rate in RATES.map(|r| r.0 as u32) {
            assert!(supported_rate(rate, true), "{rate}");
            assert_eq!(supported_rate(rate, false), !matches!(rate, 6 | 9 | 10), "{rate}");
        }
        assert!(!supported_rate(2, true));
    }

    #[test]
    fn tier_2_combiners_and_unknown_rates_are_refused() {
        assert_eq!(accepted(5, [0, 0], false), Some(5));
        assert_eq!(accepted(10, [0, 0], true), Some(10));
        assert_eq!(accepted(10, [0, 0], false), None);
        assert_eq!(accepted(7, [0, 0], true), None);
        assert_eq!(accepted(261, [0, 0], true), None);
        for combiner in 1..=4 {
            assert_eq!(accepted(5, [combiner, 0], true), None);
            assert_eq!(accepted(5, [0, combiner], true), None);
        }
    }

    #[test]
    fn caps_need_tier_1() {
        let mut options = D3D12_FEATURE_DATA_D3D12_OPTIONS6 { AdditionalShadingRatesSupported: true.into(), ..Default::default() };
        assert_eq!(Caps::of(&options), Caps::default());
        for tier in [D3D12_VARIABLE_SHADING_RATE_TIER_1, D3D12_VARIABLE_SHADING_RATE_TIER_2] {
            options.VariableShadingRateTier = tier;
            assert_eq!(Caps::of(&options), Caps { tier1: true, additional: true });
        }
        options.AdditionalShadingRatesSupported = false.into();
        assert_eq!(Caps::of(&options), Caps { tier1: true, additional: false });
    }
}
