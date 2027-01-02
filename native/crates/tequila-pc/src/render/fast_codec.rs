// SPDX-License-Identifier: GPL-3.0-or-later
//! How the Fast-Stream Cache packs textures: `LARP_PC_FAST_CACHE_CODEC`.
//!
//! * `lz4` (default): DirectStorage reads from disk, the processor unpacks ([`super::fast_unpack`]), and the card only copies — keeping the GPU
//!   compute queue free for rendering and path tracing, packing ~4x faster, and using ~88 GB for a Full cache.
//! * `gdeflate`: the card unpacks on a compute queue. Smallest on disk (~75 GB Full), but shares GPU budget with the frame and packs slower.
//!
//! Each has a version of its own in the store's keys. So one folder can hold both, neither is ever taken for the other, and who goes back to the
//! other codec finds what there was of it (as far as the store's cap has left it).

use std::io;
use std::path::Path;
use std::sync::LazyLock;

use super::gdeflate_encode::Codec;
use super::lz4::{Effort, Packer};

const ASKS: &str = "LARP_PC_FAST_CACHE_CODEC";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Format {
    GDeflate,
    #[default]
    Lz4,
}

impl Format {
    /// The one for this run.
    pub(crate) fn asked() -> Format {
        static ASKED: LazyLock<Format> = LazyLock::new(|| {
            let Some(said) = std::env::var_os(ASKS) else { return Format::default() };
            let said = said.to_string_lossy();
            Format::from_text(&said).unwrap_or_else(|| {
                tracing::warn!("{ASKS}={said}: neither `gdeflate` nor `lz4`; the cache goes on with {}", Format::default().name());
                Format::default()
            })
        });
        *ASKED
    }

    fn from_text(said: &str) -> Option<Format> {
        match said.trim().to_ascii_lowercase().as_str() {
            "" => Some(Format::default()),
            "gdeflate" => Some(Format::GDeflate),
            "lz4" => Some(Format::Lz4),
            _ => None,
        }
    }

    pub(crate) fn name(self) -> &'static str {
        match self {
            Format::GDeflate => "GDeflate",
            Format::Lz4 => "LZ4",
        }
    }

    /// `layout_version` of the store's keys: the rows are the same, what they are packed with is not.
    pub(crate) fn layout_version(self) -> u32 {
        match self {
            Format::GDeflate => 1,
            Format::Lz4 => 2,
        }
    }
}

/// Packs what goes into the cache. One for each thread.
pub(crate) enum Encoder {
    GDeflate(Codec),
    Lz4(Packer),
}

impl Encoder {
    /// `dir`: DirectStorage's, which packs GDeflate. `None`: it is not there.
    pub(crate) fn open(format: Format, dir: &Path) -> Option<Encoder> {
        match format {
            Format::GDeflate => Codec::open(dir).map(Encoder::GDeflate),
            Format::Lz4 => Some(Encoder::Lz4(Packer::default())),
        }
    }

    /// `level` as DirectStorage counts: -1 is for what is packed during play, more takes longer and saves a little.
    pub(crate) fn compress(&mut self, raw: &[u8], level: i32) -> io::Result<Vec<u8>> {
        match self {
            Encoder::GDeflate(codec) => codec.compress(raw, level),
            Encoder::Lz4(packer) => Ok(packer.pack(raw, if level < 0 { Effort::Quick } else { Effort::Thorough(16) })),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_player_says() {
        let all = [("", Some(Format::Lz4)), ("gdeflate", Some(Format::GDeflate)), (" LZ4 ", Some(Format::Lz4)), ("lz4hc", None), ("1", None)];
        for (said, is) in all {
            assert_eq!(Format::from_text(said), is, "{said:?}");
        }
        // (The first is in every store there is.)
        assert_eq!([Format::GDeflate, Format::Lz4].map(Format::layout_version), [1, 2]);
    }

    #[test]
    fn lz4_needs_no_library() {
        let absent = Path::new("Z:/no such folder");
        assert!(Encoder::open(Format::GDeflate, absent).is_none());
        let mut encoder = Encoder::open(Format::Lz4, absent).unwrap();
        let raw: Vec<u8> = (0..100_000u32).map(|i| (i / 9) as u8).collect();
        for level in [-1, 1] {
            let packed = encoder.compress(&raw, level).unwrap();
            let mut out = vec![0; raw.len()];
            assert!(packed.len() < raw.len() && super::super::lz4::unpack(&packed, &mut out).is_ok() && out == raw);
        }
    }
}
