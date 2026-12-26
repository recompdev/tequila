// Adapted from VODKA v0.8.0 / larp-more-better v0.7.0, GPL-3.0-or-later
// Adapted from larp-more-better v0.6.3, GPL-3.0-or-later.
//! Streaming AVX2/BMI2 BC7 decoding alongside Sergey Aksenov's fast-bcpack (vodka#470).
//! BC2 needs separate tables that the title does not use.

pub use fast_bcpack::{Error, TABLES_SIZE};
mod stream;

use fast_bcpack::{bc6h, bc7, format::Mode, rans};

const BUILTIN: &[u8] = include_bytes!("bcpack/bcpack-tables.bin");

/// Keep the exact v0.7.2 source and table bytes hashed by the decoded-texture
/// store. The frozen source doubles as the test oracle. A decoder change that
/// alters output must change this identity, even if the tables stay the same.
pub const IDENTITY: [&[u8]; 2] = [include_bytes!("bcpack/bcpack.rs"), BUILTIN];

#[cfg(test)]
#[rustfmt::skip]
#[path = "bcpack/bcpack.rs"]
mod reference;

/// Retain the dictionary A/B switch and its separate storage identity.
pub fn old_bc7_reading() -> bool {
    std::env::var_os("LARP_BCPACK_OLD_BC7").is_some_and(|v| v == "1")
}

pub struct Tables {
    base: fast_bcpack::Tables,
    stream: Option<Box<stream::Tables>>,
    stream_all: bool,
}

impl Tables {
    pub fn builtin() -> Result<Self, Error> {
        Self::parse(BUILTIN)
    }

    pub fn parse(bytes: &[u8]) -> Result<Self, Error> {
        Self::parse_with(bytes, old_bc7_reading())
    }

    pub fn parse_with(bytes: &[u8], old_bc7: bool) -> Result<Self, Error> {
        // Coordinator: add LARP_BCPACK_STREAM to pipeline/manifest.rs RUNTIME_ONLY.
        // LARP_BCPACK_STREAM=1/0 forces the streaming/original decoder for
        // comparisons. By default only use the faster packed BC7 path.
        let setting = std::env::var("LARP_BCPACK_STREAM").ok();
        let stream_all = setting.as_deref() == Some("1");
        let enabled = stream_all || (setting.as_deref() != Some("0") && stream::packed_available());
        // Custom control words and dictionary widths retain the original parser
        // and decoder. The packed representation is verified for the shipped data.
        let stream = if enabled && bytes == BUILTIN {
            stream::Tables::parse_with(bytes, old_bc7)
                .ok()
                .map(Box::new)
        } else {
            None
        };
        if !old_bc7 || bytes.len() != TABLES_SIZE {
            return fast_bcpack::Tables::parse(bytes).map(|base| Self {
                base,
                stream,
                stream_all,
            });
        }
        // The legacy reader skipped the first i16 after the two widths and
        // zero-filled the last index. Apply this before width normalization.
        const INDICES: usize = 50 + 2;
        const ENTRY: usize = INDICES + 32 * 2;
        let mut bytes = bytes.to_vec();
        for entry in bytes[TABLES_SIZE - 255 * ENTRY..].chunks_exact_mut(ENTRY) {
            entry.copy_within(INDICES + 2.., INDICES);
            entry[ENTRY - 2..].fill(0);
        }
        fast_bcpack::Tables::parse(&bytes).map(|base| Self {
            base,
            stream,
            stream_all,
        })
    }
}

/// Decode as many blocks as fit in `dst`, ignoring trailing source bytes.
pub fn decode(bc: u8, src: &[u8], dst: &mut [u8], tables: &Tables) -> Result<(), Error> {
    if (bc == 7 || tables.stream_all)
        && let Some(t) = &tables.stream
        && decode_stream(bc, src, dst, t)
    {
        return Ok(());
    }
    match fast_bcpack::decode(bc, src, dst, &tables.base) {
        Err(error) if matches!(bc, 6 | 7) && !dst.is_empty() && dst.len().is_multiple_of(16) => {
            decode_controls(bc, src, dst, &tables.base, error)
        }
        result => result,
    }
}

// A stream may fail after writing complete chunks. Publish only successful
// results and retry failures through the original decoder for its exact
// errors and control-prefix writes. Bound retained scratch per worker.
fn decode_stream(bc: u8, src: &[u8], dst: &mut [u8], tables: &stream::Tables) -> bool {
    const MAX_RETAINED: usize = 16 << 20;
    thread_local! {
        static OUTPUT: std::cell::RefCell<Vec<u8>> = const { std::cell::RefCell::new(Vec::new()) };
    }
    let len = dst.len();
    let mut run = |buf: &mut Vec<u8>| {
        if buf.len() < len {
            buf.reserve_exact(len - buf.len());
            buf.resize(len, 0);
        }
        if stream::decode(bc, src, &mut buf[..len], tables).is_err() {
            return false;
        }
        dst.copy_from_slice(&buf[..len]);
        true
    };
    if len > MAX_RETAINED {
        run(&mut Vec::new())
    } else {
        OUTPUT.with_borrow_mut(run)
    }
}

/// The reference ignores BC7's reserved control bit. It also writes the
/// valid prefix before reporting an undefined BC6H/BC7 control, but never
/// writes anything on entropy errors. Only retry these formats on failure.
#[cold]
fn decode_controls(
    bc: u8,
    src: &[u8],
    dst: &mut [u8],
    tables: &fast_bcpack::Tables,
    error: Error,
) -> Result<(), Error> {
    let mode = if bc == 6 { Mode::Bc6h } else { Mode::Bc7 };
    let Ok(mut lanes) = rans::decode_slice(src, mode.alphabet_bits(), dst.len() / 8) else {
        return Err(error);
    };
    let invalid = lanes.lane(15).chunks_exact(2).position(|pair| {
        if bc == 6 {
            pair[0] >= 14
        } else {
            tables.bc7.control[bc7::control_code(pair[0], pair[1])].is_none()
        }
    });
    if let Some(block) = invalid {
        if block == 0 {
            return Err(error);
        }
        // Compact the lane-major symbols to just the preceding blocks.
        let keep = block * 2;
        for lane in 1..lanes.lanes {
            let start = lane * lanes.target;
            lanes.symbols.copy_within(start..start + keep, lane * keep);
        }
        lanes.target = keep;
        lanes.symbols.truncate(lanes.lanes * keep);
    }
    let blocks = if bc == 6 {
        bc6h::assemble(&lanes, &tables.bc6h)?.blocks
    } else {
        bc7::assemble(&lanes, &tables.bc7).blocks
    };
    dst[..blocks.len()].copy_from_slice(&blocks);
    if invalid.is_some() {
        Err(error)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod parity;
