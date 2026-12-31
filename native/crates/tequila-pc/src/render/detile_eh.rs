//! Fixed-size runs straight into the upload footprint, after EngineHook's copy_runs and detile_rows.
//! The title supplies CPU bytes. Keep Card's pooled staging and copy queue, and avoid fetching
//! destination lines into the CPU cache just to overwrite them and hand them to the card.

use larp_formats::texture::{Dimension, Swizzle};

use super::files_tiles::{Read, Rows, place};

/// Small levels don't amortize streaming stores. From 8 MiB on, keep Layout::detile's worker pool.
const MIN_BYTES: usize = 256 << 10;
const PARALLEL_BYTES: usize = 8 << 20;

/// False leaves the entire piece to Layout::detile, including partial tiles and mip tails.
pub(super) fn lay(read: &Read<'_>, mip: u32, slice: u32, rows: Rows, to: &mut [u8]) -> bool {
    if !(MIN_BYTES..PARALLEL_BYTES).contains(&to.len()) || to.as_ptr().align_offset(64) != 0 {
        return false;
    }
    let layout = read.image;
    let d = &layout.desc;
    let Some(m) = layout.mips.get(mip as usize) else { return false };
    if d.dimension != Dimension::Tex2d || d.samples != 1 || slice >= layout.slices
        || m.tail.is_some() || m.width != m.pitch || m.height != m.rows
        || rows.pitch != m.width * d.element_bytes || rows.rows != m.height || rows.depth != 1
        || !std::is_x86_feature_detected!("avx2")
    {
        return false;
    }

    // A streamed slice can start anywhere in the image. Use its place directly, without cloning
    // the layout and rebasing its mip offsets for a partial read.
    let (from, end) = place(layout, mip, slice);
    let Some(start) = from.checked_sub(read.offset) else { return false };
    let Some(src) = read.bytes.get(start as usize..(end - read.offset) as usize) else { return false };
    if src.len() != to.len() {
        return false;
    }
    let pitch = rows.pitch as usize;
    // SAFETY: AVX2 and line alignment checked above. The whole tiles fill exactly the output rows.
    unsafe {
        match (d.swizzle, d.element_bytes) {
            (Swizzle::SW_4KB_S, 8 | 16) => bands::<4, 256>(src, to, pitch),
            (Swizzle::SW_64KB_S, 8 | 16) => bands::<16, 256>(src, to, pitch),
            (Swizzle::SW_4KB_S, 2 | 4) => bands::<2, 1024>(src, to, pitch),
            (Swizzle::SW_64KB_S, 2 | 4) => bands::<8, 1024>(src, to, pitch),
            _ => return false,
        }
    }
    true
}

/// The standard thin pattern interleaves Y, X above the 256-byte microtile. Extract one axis.
fn even_bits(i: usize) -> usize {
    (i & 1) | ((i >> 1) & 2) | ((i >> 2) & 4) | ((i >> 3) & 8)
}

/// Read in file order. Group just enough microtiles to write whole 64-byte lines. With 8/16-byte
/// elements one microtile gives four lines. With 2/4-byte elements a 2x2 group gives sixteen.
/// Each tile is SIDE by SIDE groups. A band spans one row of tiles.
///
/// # Safety
/// Requires AVX2, a 64-byte aligned destination and complete tiles as checked by `lay`.
#[target_feature(enable = "avx2")]
unsafe fn bands<const SIDE: usize, const GROUP: usize>(src: &[u8], to: &mut [u8], pitch: usize) {
    use std::arch::x86_64::{_mm_loadu_si128, _mm_sfence, _mm256_set_m128i, _mm256_stream_si256};

    let groups = src.as_chunks::<GROUP>().0;
    let lines = to.as_chunks_mut::<64>().0;
    let width = pitch / 64;
    let height = GROUP / 64;
    for (tiles, band) in groups.chunks_exact(width * SIDE).zip(lines.chunks_exact_mut(width * height * SIDE)) {
        for (i, tile) in tiles.chunks_exact(SIDE * SIDE).enumerate() {
            for (j, group) in tile.iter().enumerate() {
                let base = i * SIDE + even_bits(j >> 1) + height * even_bits(j) * width;
                for row in 0..height {
                    let line = &mut band[base + row * width];
                    // Within a 2x2 group, bit 8 selects the lower microtile, bit 9 the right one.
                    let (start, step, half) = if GROUP == 256 {
                        (row * 16, 64, 128)
                    } else {
                        ((row & 7) * 16 + (row >> 3) * 256, 128, 512)
                    };
                    for x in 0..2 {
                        // SAFETY: the last 16-byte load starts at 240 or 1008 respectively.
                        // Each exclusive, aligned line gets two disjoint 32-byte stores.
                        unsafe {
                            let a = group.as_ptr().add(start + x * half);
                            let pair = _mm256_set_m128i(_mm_loadu_si128(a.add(step).cast()), _mm_loadu_si128(a.cast()));
                            _mm256_stream_si256(line.as_mut_ptr().add(x * 32).cast(), pair);
                        }
                    }
                }
            }
        }
    }
    // Order the non-temporal writes before the caller can publish or read the staging bytes.
    _mm_sfence();
}
