//! Where each lamp's light begins along the view, and where the farthest ends: sixteen lamps at a time, eight, or one.
//!
//! The operations on each lamp and their order are the game's, so every width has the same bits: three differences times three numbers, the first two
//! products added, the third added to nought, and the sums added; then how far the light reaches taken from that, and added to it.
use std::arch::x86_64::*;

use super::{MOST, Row};

/// The address of the game's lamps.
#[derive(Clone, Copy)]
pub(super) struct Lamps(pub *const u8);

/// Bytes from one lamp to the next.
pub(super) const LAMP: usize = 0x3D0;
// In a lamp: three numbers of where it is, how far it reaches, how wide it is, its kind, and by how much its reach may be larger.
pub(super) const REACHES: usize = 0x40;
pub(super) const WIDE: usize = 0x70;
pub(super) const KIND: usize = 0x84;
pub(super) const LARGER: usize = 0x33C;
/// The kind whose reach has half its width added.
pub(super) const TUBE: u32 = 4;
/// Lamps from here on have offsets that could be too large for 32 bits with a sign. (The game has a few thousand.)
const LAST: u32 = 1 << 21;

/// The draw list's view: which way it looks, from where, and where the farthest light ends.
#[repr(C, align(16))]
pub(super) struct View {
    pub along: [f32; 4],
    pub from: [f32; 4],
    pub farthest: *mut f32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
#[repr(u8)]
pub(super) enum Form {
    One,
    Eight,
    Sixteen,
}

impl From<u8> for Form {
    fn from(n: u8) -> Self {
        [Form::One, Form::Eight, Form::Sixteen][usize::from(n.min(2))]
    }
}

/// Those this processor has. (Without AVX2 and FMA the game would not run either.)
pub(super) fn forms() -> &'static [Form] {
    let eight = is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma");
    match eight {
        true if is_x86_feature_detected!("avx512f") => &[Form::One, Form::Eight, Form::Sixteen],
        true => &[Form::One, Form::Eight],
        false => &[],
    }
}

/// Fills `near` with where the light of each row's lamp begins, and returns where the farthest ends. None: some lamp's numbers are none, or it is
/// too far back in the table. (Then `near` means nothing.)
///
/// # Safety
/// Each row names one of `lamps`, and the processor has `form`.
pub(super) unsafe fn work_out(form: Form, lamps: Lamps, rows: &[Row], view: &View, near: &mut [f32; MOST]) -> Option<f32> {
    if rows.is_empty() || rows.len() > MOST {
        return None;
    }
    let mut at = [0i32; MOST];
    let mut all = 0;
    for (at, row) in at.iter_mut().zip(rows) {
        all |= row.0[0];
        *at = row.0[0].wrapping_mul(LAMP as u32) as i32;
    }
    if all >= LAST {
        return None;
    }
    let lanes = match form {
        Form::One => 1,
        Form::Eight => 8,
        Form::Sixteen => 16,
    };
    // The last few are filled up with the first lamp, which changes nothing of the farthest.
    let filled = rows.len().next_multiple_of(lanes);
    let first = at[0];
    at[rows.len()..filled].fill(first);
    // SAFETY: by contract: each offset is one of a lamp, and the processor has what the form needs.
    let far = unsafe {
        match form {
            Form::One => one(lamps, &at[..filled], view, near),
            Form::Eight => eight(lamps, &at[..filled], view, near),
            Form::Sixteen => sixteen(lamps, &at[..filled], view, near),
        }
    };
    far.is_finite().then_some(far)
}

/// (A number that is none goes on to the end in `odd`: the largest of several would forget it.)
#[target_feature(enable = "avx2,fma")]
unsafe fn one(lamps: Lamps, at: &[i32], view: &View, near: &mut [f32; MOST]) -> f32 {
    let (along, from) = (view.along, view.from);
    let (mut farthest, mut odd) = (f32::NEG_INFINITY, false);
    for (&at, near) in at.iter().zip(near) {
        // SAFETY: by the caller's contract.
        unsafe {
            let lamp = lamps.0.add(at as usize);
            let number = |place: usize| lamp.add(place).cast::<f32>().read();
            let part = |n: usize| (number(n * 4) - from[n]) * along[n];
            let far = (part(0) + part(1)) + (part(2) + 0.0);
            let reach = number(REACHES);
            let reach = if lamp.add(KIND).cast::<u32>().read() == TUBE { number(WIDE).mul_add(0.5, reach) } else { reach };
            let larger = reach * number(LARGER);
            let reach = if reach > larger { reach } else { larger };
            *near = far - reach;
            let far = far + reach;
            odd |= near.is_nan() | far.is_nan();
            farthest = if farthest > far { farthest } else { far };
        }
    }
    if odd { f32::NAN } else { farthest }
}

#[target_feature(enable = "avx2,fma")]
unsafe fn eight(lamps: Lamps, at: &[i32], view: &View, near: &mut [f32; MOST]) -> f32 {
    let of_all = |n: f32| _mm256_set1_ps(n);
    let (along, from) = (view.along.map(of_all), view.from.map(of_all));
    let (mut farthest, mut odd) = (of_all(f32::NEG_INFINITY), _mm256_setzero_ps());
    for (at, near) in at.chunks_exact(8).zip(near.chunks_exact_mut(8)) {
        // SAFETY: by the caller's contract, and eight of each.
        unsafe {
            let at = _mm256_loadu_si256(at.as_ptr().cast());
            let number = |place: usize| _mm256_i32gather_ps::<1>(lamps.0.add(place).cast(), at);
            let part = |n: usize| _mm256_mul_ps(_mm256_sub_ps(number(n * 4), from[n]), along[n]);
            let far = _mm256_add_ps(_mm256_add_ps(part(0), part(1)), _mm256_add_ps(part(2), _mm256_setzero_ps()));
            let tube = _mm256_cmpeq_epi32(_mm256_castps_si256(number(KIND)), _mm256_set1_epi32(TUBE as i32));
            let reach = number(REACHES);
            let reach = _mm256_blendv_ps(reach, _mm256_fmadd_ps(number(WIDE), of_all(0.5), reach), _mm256_castsi256_ps(tube));
            let reach = _mm256_max_ps(reach, _mm256_mul_ps(reach, number(LARGER)));
            let (begins, ends) = (_mm256_sub_ps(far, reach), _mm256_add_ps(far, reach));
            _mm256_storeu_ps(near.as_mut_ptr(), begins);
            odd = _mm256_or_ps(odd, _mm256_cmp_ps::<_CMP_UNORD_Q>(begins, ends));
            farthest = _mm256_max_ps(farthest, ends);
        }
    }
    if _mm256_movemask_ps(odd) != 0 {
        return f32::NAN;
    }
    let half = _mm_max_ps(_mm256_castps256_ps128(farthest), _mm256_extractf128_ps::<1>(farthest));
    let pair = _mm_max_ps(half, _mm_movehl_ps(half, half));
    _mm_cvtss_f32(_mm_max_ss(pair, _mm_movehdup_ps(pair)))
}

#[target_feature(enable = "avx512f,avx2,fma")]
unsafe fn sixteen(lamps: Lamps, at: &[i32], view: &View, near: &mut [f32; MOST]) -> f32 {
    let of_all = |n: f32| _mm512_set1_ps(n);
    let (along, from) = (view.along.map(of_all), view.from.map(of_all));
    let (mut farthest, mut odd) = (of_all(f32::NEG_INFINITY), 0);
    for (at, near) in at.chunks_exact(16).zip(near.chunks_exact_mut(16)) {
        // SAFETY: by the caller's contract, and sixteen of each.
        unsafe {
            let at = _mm512_loadu_si512(at.as_ptr().cast());
            let number = |place: usize| _mm512_i32gather_ps::<1>(at, lamps.0.add(place).cast());
            let part = |n: usize| _mm512_mul_ps(_mm512_sub_ps(number(n * 4), from[n]), along[n]);
            let far = _mm512_add_ps(_mm512_add_ps(part(0), part(1)), _mm512_add_ps(part(2), _mm512_setzero_ps()));
            let tube = _mm512_cmpeq_epi32_mask(_mm512_castps_si512(number(KIND)), _mm512_set1_epi32(TUBE as i32));
            let reach = number(REACHES);
            let reach = _mm512_mask_blend_ps(tube, reach, _mm512_fmadd_ps(number(WIDE), of_all(0.5), reach));
            let reach = _mm512_max_ps(reach, _mm512_mul_ps(reach, number(LARGER)));
            let (begins, ends) = (_mm512_sub_ps(far, reach), _mm512_add_ps(far, reach));
            _mm512_storeu_ps(near.as_mut_ptr(), begins);
            odd |= _mm512_cmp_ps_mask::<_CMP_UNORD_Q>(begins, ends);
            farthest = _mm512_max_ps(farthest, ends);
        }
    }
    if odd != 0 { f32::NAN } else { _mm512_reduce_max_ps(farthest) }
}
