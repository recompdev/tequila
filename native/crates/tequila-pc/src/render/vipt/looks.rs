//! What the programs of ours count, in the log: every ten seconds or so the head of their memory is copied to where the processor reads it, once the card
//! is through with the list. Nobody waits for it.
use std::sync::Mutex;
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::*;

use super::tracer::{self, Tracer};
use super::held;
use crate::d3d::err;

/// As far as `shared.hlsli` has numbers for people.
const BYTES: u64 = 12288;
/// One in so many frames, and the first soon.
const EVERY: u64 = 600;
const FIRST: u64 = 60;

pub(super) struct Look {
    buffer: ID3D12Resource,
    since: Instant,
    frame: u64,
}

// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Look {}

fn buffer(device: &ID3D12Device) -> Result<ID3D12Resource, String> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: BYTES,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let properties = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_READBACK, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { device.CreateCommittedResource(&properties, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COPY_DEST, None, &mut made) }.map_err(err("a buffer to read"))?;
    made.ok_or_else(|| "no buffer to read".into())
}

/// Behind a frame of ours, in its list.
pub(super) fn ask(looks: &Mutex<Option<Look>>, device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, tracer: &Tracer, frame: u64) {
    if frame % EVERY != FIRST {
        return;
    }
    let mut look = held(looks);
    if look.is_some() {
        return;
    }
    let Ok(buffer) = buffer(device) else { return };
    // SAFETY: an open list; both buffers live until it has run ([`tell`] keeps the one, the engine's owner the other).
    unsafe { list.CopyBufferRegion(&buffer, 0, tracer.buffer(), 0, BYTES) };
    tracer::all_is_seen(list);
    *look = Some(Look { buffer, since: Instant::now(), frame });
}

/// Once the card is through with it.
pub(super) fn tell(looks: &Mutex<Option<Look>>, through: impl Fn(Instant) -> bool) {
    let Some(look) = held(looks).take_if(|l| through(l.since)) else { return };
    let mut at = std::ptr::null_mut();
    // SAFETY: a buffer of ours of that many bytes, which the card is through with; a place for its address.
    let words: Vec<u32> = unsafe {
        if look.buffer.Map(0, None, Some(&mut at)).is_err() || at.is_null() {
            return;
        }
        let words = std::slice::from_raw_parts(at.cast::<u32>(), BYTES as usize / 4).to_vec();
        look.buffer.Unmap(0, Some(&D3D12_RANGE::default()));
        words
    };
    tracing::info!("VIPT, frame {}: {}", look.frame, said(&words));
}

/// The numbers of `shared.hlsli` that say whether it all goes as it should.
fn said(words: &[u32]) -> String {
    let word = |at: usize| words[at / 4];
    let real = |at: usize| f32::from_bits(word(at));
    const PATH: usize = 9216;
    // Of the light, the engine's and ours: the mean over every 256th pixel of the frame before. (This one's are added up behind the copy.)
    let mean = |sum: usize, count: usize| f64::from(word(PATH + sum)) / f64::from(word(PATH + count).max(1)) / 4096.0;
    let [theirs, ours] = [464, 468].map(|at| mean(at, 472));
    let marks = word(PATH + 128);
    let last = (0..marks.min(16)).rev().map(|i| word(PATH + 132 + ((marks - 1 - i) as usize & 63) * 4) & 255);
    format!(
        "tick {}, {} x {}; exposure {:.4}, sun {}, {} lamps ({} of them of the lists); {} rays, {} to the sky; records {}+{}; light {theirs:.4} before, {ours:.4} ours; passes {:?}",
        word(0),
        word(16),
        word(20),
        real(28),
        if word(60) != 0 { "up" } else { "down" },
        word(76),
        word(PATH + 388),
        word(384),
        word(388),
        word(32),
        word(36),
        last.collect::<Vec<_>>(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_are_read_where_the_programs_put_them() {
        let mut words = vec![0u32; BYTES as usize / 4];
        (words[0], words[4], words[5]) = (77, 1707, 960);
        (words[(9216 + 464) / 4], words[(9216 + 468) / 4], words[(9216 + 472) / 4]) = (4096, 8192, 2);
        words[(9216 + 128) / 4] = 65;
        words[(9216 + 132) / 4] = 77 << 8 | 4;
        let said = said(&words);
        assert!(said.starts_with("tick 77, 1707 x 960") && said.contains("light 0.5000 before, 1.0000 ours"), "{said}");
        assert!(said.ends_with("4]"), "the last mark is the 65th, in the first place again: {said}");
    }
}
