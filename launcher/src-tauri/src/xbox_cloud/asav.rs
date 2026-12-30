//! What a story save says of itself: the plain header of the game's own save file, the same on an
//! Xbox and here.
//!
//! The layout, its checksum and the "Save Game Header" are from Save Garage's `engine/xboxsave.py`
//! (NotHGM, GPL-3.0), there ported from gta6-ps5-to-victory by Noamb15 (MIT, Copyright (c) 2026
//! Noamb15; notice in ATTRIBUTION.md). The save's content stays encrypted: no key is needed to copy
//! a save as it is.

use anyhow::{Result, ensure};

pub const DATA: &str = "Save Game Data";
pub const HEADER: &str = "Save Game Header";

const SIZE: usize = 0x170;
const TRAILER: usize = 32;
const CHECKSUM: usize = 0x160;
const SEED: u32 = 0x4BF6_72ED;

#[derive(Debug, Clone, PartialEq)]
pub struct Story {
    pub title: String,
    /// When the game saved, in seconds since 1970.
    pub time: u64,
    pub percent: Option<f32>,
}

/// Jenkins one-at-a-time over signed bytes, as the game hashes.
fn joaat(data: &[u8], seed: u32) -> u32 {
    let mut x = data.iter().fold(seed, |x, &byte| {
        let x = x.wrapping_add(byte as i8 as u32);
        let x = x.wrapping_add(x << 10);
        x ^ (x >> 6)
    });
    x = x.wrapping_add(x << 3);
    x ^= x >> 11;
    x.wrapping_add(x << 15)
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

fn checksum(data: &[u8]) -> u32 {
    let mut header = data[..SIZE].to_vec();
    header[CHECKSUM..CHECKSUM + 4].fill(0);
    joaat(&header, SEED)
}

/// The 296 bytes the game keeps next to a save's data, made from the data alone.
fn header_of(data: &[u8]) -> Vec<u8> {
    let mut out = vec![0; 0x128];
    out[..4].copy_from_slice(&6u32.to_le_bytes());
    out[4..8].copy_from_slice(&(data.len() as u32).to_le_bytes());
    out[8..12].copy_from_slice(&joaat(data, 0).to_le_bytes());
    out[0x10..0x18].copy_from_slice(&data[0x20..0x28]);
    out[0x18..0x1C].copy_from_slice(&data[0x154..0x158]);
    out[0x1C..0x24].copy_from_slice(&data[0x18..0x20]);
    out[0x24..0x124].copy_from_slice(&data[0x28..0x128]);
    let chain = [
        (0x10, 0x18),
        (0x24, 0x124),
        (0x18, 0x1C),
        (0x1C, 0x20),
        (0x20, 0x24),
        (0x08, 0x0C),
    ]
    .into_iter()
    .fold(0, |seed, (from, to)| joaat(&out[from..to], seed));
    out[0x0C..0x10].copy_from_slice(&chain.to_le_bytes());
    out
}

/// Reads a story save, and refuses one that is cut off, damaged or of another platform.
pub fn read(data: &[u8], header: &[u8]) -> Result<Story> {
    ensure!(
        data.len() > SIZE + TRAILER && &data[..4] == b"ASAV",
        "This is not a GTA VI story save"
    );
    ensure!(
        u32_at(data, 4) == 2 && u32_at(data, 0x14) as usize == SIZE,
        "This save is not in the Xbox format"
    );
    ensure!(
        u32_at(data, 8) == 1 && u32_at(data, 0xC) == 3 && u32_at(data, 0x10) == 0x180,
        "This is not a GTA VI story save"
    );
    ensure!(
        u32_at(data, CHECKSUM) == checksum(data) && u32_at(data, 0x168) as usize == data.len(),
        "This save is damaged or incomplete"
    );
    ensure!(
        header == header_of(data),
        "This save's header does not belong to its data"
    );
    let units: Vec<u16> = data[0x28..0x128]
        .as_chunks()
        .0
        .iter()
        .map(|c| u16::from_le_bytes(*c))
        .take_while(|&c| c != 0)
        .collect();
    let percent = f32::from_le_bytes(data[0x158..0x15C].try_into().unwrap());
    Ok(Story {
        title: String::from_utf16_lossy(&units),
        time: u64::from_le_bytes(data[0x20..0x28].try_into().unwrap()),
        percent: percent.is_finite().then_some(percent),
    })
}

/// A save with a right header around content that is none, for tests.
#[cfg(test)]
pub fn sample(title: &str, time: u64, content: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let mut data = vec![0; SIZE];
    data[..4].copy_from_slice(b"ASAV");
    for (at, value) in [
        (4, 2u32),
        (8, 1),
        (0xC, 3),
        (0x10, 0x180),
        (0x14, SIZE as u32),
    ] {
        data[at..at + 4].copy_from_slice(&value.to_le_bytes());
    }
    data[0x20..0x28].copy_from_slice(&time.to_le_bytes());
    for (n, unit) in title.encode_utf16().enumerate() {
        data[0x28 + n * 2..0x2A + n * 2].copy_from_slice(&unit.to_le_bytes());
    }
    data[0x158..0x15C].copy_from_slice(&42.5f32.to_le_bytes());
    data.extend_from_slice(content);
    data.extend_from_slice(&[7; TRAILER]);
    let end = data.len() as u32;
    data[0x168..0x16C].copy_from_slice(&end.to_le_bytes());
    let sum = checksum(&data);
    data[CHECKSUM..CHECKSUM + 4].copy_from_slice(&sum.to_le_bytes());
    let header = header_of(&data);
    (data, header)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_story_save_and_refuses_a_changed_one() {
        let (data, header) = sample("Slam Dunk", 1_797_000_000, b"content");
        assert_eq!(
            read(&data, &header).unwrap(),
            Story {
                title: "Slam Dunk".into(),
                time: 1_797_000_000,
                percent: Some(42.5)
            }
        );
        // (As Save Garage's xboxsave.py makes them of the same save.)
        assert_eq!(
            (
                u32_at(&data, CHECKSUM),
                u32_at(&header, 8),
                u32_at(&header, 0xC)
            ),
            (0x4EE6_F222, 181_480_722, 4_017_617_586)
        );
        for at in [4, 0x28, 0x170] {
            let mut other = data.clone();
            other[at] ^= 1;
            assert!(read(&other, &header).is_err(), "{at:#x}");
        }
        assert!(read(&data[..data.len() - 1], &header).is_err());
        assert!(read(b"ASAV", &header).is_err());
    }
}
