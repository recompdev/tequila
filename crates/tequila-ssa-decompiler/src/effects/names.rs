//! Which programs draw an effect: the names of their entry points, that the
//! containers carry. A name says where an effect has to be; whether it is there
//! is answered by [`super::leave_out`], which finds it in the program or not.

use super::Effects;

/// The largest container of a program that draws one, with room.
pub const MAX_CONTAINER: usize = 65_536;

const NONE: Effects = Effects::NONE;
const DEPTH_OF_FIELD: Effects = Effects { depth_of_field: true, ..NONE };

/// The start of a name, what follows somewhere behind it, and what is drawn.
/// The number in a name is that of the source file.
const NAMES: [(&str, &str, Effects); 14] = [
    // The last composites; those of the depth of field have names like them.
    ("PS_Composite", "_97148495_", Effects { vignette: true, gradient: true, ..NONE }),
    ("PS_LateComposite", "_", Effects { vignette: true, ..NONE }),
    ("PS_EarlyComposite_HeatHaze_", "_", Effects { gradient: true, heat_haze: true, ..NONE }),
    // It measures the picture as the composites draw it.
    ("CS_ComputeLuminanceBilateralGrid", "_", Effects { gradient: true, ..NONE }),
    ("CS_ApplyDiffusionInScattering_HeatHaze", "_", Effects { heat_haze: true, ..NONE }),
    ("CS_IndirectApplyDiffusionInScattering_HeatHaze", "_", Effects { heat_haze: true, ..NONE }),
    ("PS_CopyColorAndCoC", "_", DEPTH_OF_FIELD),
    ("PS_DownsampleColorAndCoC", "_", DEPTH_OF_FIELD),
    ("PS_ClassificationTileDownsampleHorizontal", "_", DEPTH_OF_FIELD),
    ("CS_", "TileClassificationDownsample8x8_", DEPTH_OF_FIELD),
    ("CS_SceneColorTemporalResolve", "DOFAware_", DEPTH_OF_FIELD),
    ("PS_Composite", "_1c84c9be_", DEPTH_OF_FIELD),
    ("PS_CompositeIndirectDrawBlend", "_", DEPTH_OF_FIELD),
    ("CS_Composite", "_19260497_", DEPTH_OF_FIELD),
];

/// The effects the program of `container` draws, by its name.
pub fn drawn_by(container: &[u8]) -> Effects {
    if container.len() > MAX_CONTAINER {
        return NONE;
    }
    let mut all = 0;
    for name in container.split(|c| !c.is_ascii_alphanumeric() && *c != b'_').filter(|name| name.len() > 8) {
        let has = |part: &str| name.windows(part.len()).any(|w| w == part.as_bytes());
        for (start, part, drawn) in NAMES {
            if name.starts_with(start.as_bytes()) && has(part) {
                all |= drawn.bits();
            }
        }
    }
    Effects::from_bits(all)
}
