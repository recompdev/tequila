//! The console's four words of a sampler that a program holds itself.
//!
//! Every field is said or refused by name (requirement H3): a sampler that is
//! nearly the right one is a wrong picture that nobody is told of.

use crate::clean::{Border, Filter, Fold, Sampler, Test, Wrap};

/// The sampler in the console's four words, or what of it a PC has no word for.
/// A field that is not read here does nothing: the third axis goes by the other
/// two, and the rest are hints.
pub(super) fn decode(w: &[u32], compares: bool) -> Result<Sampler, &'static str> {
    let bits = |k: usize, at: u32, n: u32| w[k] >> at & ((1 << n) - 1);
    if bits(0, 15, 1) != 0 {
        return Err("a sampler that counts in texels");
    }
    if bits(0, 20, 1) != 0 {
        return Err("a sampler that undoes a gamma");
    }
    let mut wrap = [Wrap::Wrap; 3];
    for (k, to) in wrap.iter_mut().enumerate() {
        *to = match bits(0, 3 * k as u32, 3) {
            0 => Wrap::Wrap,
            1 => Wrap::Mirror,
            2 => Wrap::Clamp,
            3 => Wrap::MirrorOnce,
            6 => Wrap::Border,
            _ => return Err("a sampler's address mode"),
        };
    }
    let anisotropy = match bits(0, 9, 3) {
        power @ 0..=4 => 1 << power,
        _ => return Err("a sampler's anisotropy"),
    };
    let filter = |at: u32| match bits(2, at, 2) {
        0 => Ok(Filter::Point),
        1 => Ok(Filter::Linear),
        // Points along the axis: with one of them, a point.
        2 if anisotropy == 1 => Ok(Filter::Point),
        2 => Err("a sampler that takes several points"),
        _ => Ok(Filter::Anisotropic),
    };
    let (mag, min) = (filter(20)?, filter(22)?);
    if (mag == Filter::Anisotropic) != (min == Filter::Anisotropic) {
        return Err("a sampler that is anisotropic one way only");
    }
    let (mip, least_lod, most_lod) = match bits(2, 26, 2) {
        // No mip filter: the first level of the view and no other.
        0 => (Filter::Point, 0, 0),
        1 => (Filter::Point, bits(1, 0, 12), bits(1, 12, 12)),
        2 => (Filter::Linear, bits(1, 0, 12), bits(1, 12, 12)),
        _ => return Err("a sampler's mip filter"),
    };
    // In 1/256; a PC has -16 to 15.99.
    let lod_bias = ((bits(2, 0, 14) << 2) as i16) >> 2;
    if !(-16 * 256..=15 * 256 + 253).contains(&lod_bias) {
        return Err("a sampler's bias");
    }
    const TESTS: [Test; 8] = [
        Test::Never,
        Test::Less,
        Test::Equal,
        Test::LessEqual,
        Test::Greater,
        Test::NotEqual,
        Test::GreaterEqual,
        Test::Always,
    ];
    let fold = match bits(0, 29, 2) {
        0 => Fold::Average,
        1 if !compares => Fold::Minimum,
        2 if !compares => Fold::Maximum,
        _ => return Err("a sampler's fold"),
    };
    let border = match bits(3, 30, 2) {
        0 => Border::TransparentBlack,
        1 => Border::OpaqueBlack,
        2 => Border::OpaqueWhite,
        _ => return Err("a sampler's own border colour"),
    };
    Ok(Sampler {
        min,
        mag,
        mip,
        anisotropy,
        wrap,
        least_lod: least_lod as u16,
        most_lod: most_lod as u16,
        lod_bias,
        fold,
        test: TESTS[bits(0, 12, 3) as usize],
        border,
        // The bit for a cut is clear. Between texels nobody can tell.
        rounds: min == Filter::Point && mag == Filter::Point && bits(0, 27, 1) == 0,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Linear, wrapped, all levels.
    const PLAIN: [u32; 4] = [0, 0xFFF << 12, 1 << 20 | 1 << 22 | 2 << 26, 0];

    fn with(k: usize, bits: u32) -> [u32; 4] {
        let mut w = PLAIN;
        w[k] |= bits;
        w
    }

    #[test]
    fn a_plain_sampler_keeps_its_fields() {
        let s = decode(&with(2, 0x3F00), false).unwrap();
        assert_eq!((s.min, s.mag, s.mip), (Filter::Linear, Filter::Linear, Filter::Linear));
        assert_eq!((s.least_lod, s.most_lod, s.lod_bias, s.anisotropy), (0, 0xFFF, -256, 1));
    }

    /// Without a mip filter the console reads the first level whatever the
    /// limits say; the next filter up goes by them.
    #[test]
    fn no_mip_filter_is_the_first_level_only() {
        let of = |mip: u32| decode(&[0, 0xFFF << 12 | 0x100, mip << 26, 0], false).unwrap();
        assert_eq!((of(0).mip, of(0).least_lod, of(0).most_lod), (Filter::Point, 0, 0));
        assert_eq!((of(1).mip, of(1).least_lod, of(1).most_lod), (Filter::Point, 0x100, 0xFFF));
    }

    #[test]
    fn anisotropic_points_are_a_point_where_there_is_one() {
        let of = |power: u32, filter: u32| decode(&[power << 9, 0, filter << 20 | filter << 22 | 2 << 26, 0], false);
        assert_eq!(of(0, 2).unwrap().min, Filter::Point);
        assert_eq!(of(1, 2), Err("a sampler that takes several points"));
        assert_eq!(of(4, 3).map(|s| (s.min, s.anisotropy)), Ok((Filter::Anisotropic, 16)));
    }

    #[test]
    fn what_a_pc_has_no_word_for_is_refused_by_name() {
        for (k, bits, why) in [
            (0, 1 << 15, "a sampler that counts in texels"),
            (0, 1 << 20, "a sampler that undoes a gamma"),
            (0, 5 << 9, "a sampler's anisotropy"),
            (0, 4, "a sampler's address mode"),
            (0, 3 << 29, "a sampler's fold"),
            (2, 1 << 26, "a sampler's mip filter"),
            (2, 2 << 20, "a sampler that is anisotropic one way only"),
            (2, 0x1000, "a sampler's bias"),
            (3, 3 << 30, "a sampler's own border colour"),
        ] {
            assert_eq!(decode(&with(k, bits), false), Err(why));
        }
        assert_eq!(decode(&with(0, 1 << 29), true), Err("a sampler's fold"));
        assert!(decode(&with(0, 1 << 29), false).is_ok());
    }
}
