//! The memory of the paths, and how large a picture there is room for.
//!
//! All that VIPT keeps lies in one buffer of the card's, laid out by `shared.hlsli`: some 207 bytes for each pixel of the picture before DLSS makes it
//! larger, used or not. The programs have the numbers built in, so there is a set of them for each of [`SIZES`]. Whoever writes there goes by buffer
//! and programs together ([`super::tracer::Tracer`] holds both): a program for another size would find nothing where it looks, or write past the end.

use std::time::{Duration, Instant};

use windows::Win32::Graphics::Direct3D12::*;
use windows::core::Interface;

use super::super::{card, limit};
use crate::d3d::err;

/// How many pixels the picture may have. The first does for 2560 x 1440 with DLSS Quality and most else, the second for wide screens with it, the
/// third for 3440 x 1440 without upscaling and 4K with it, the fourth for native 4K. (`SIZES` of `build_vipt.rs`, `PIXELS` in `shared.hlsli`.)
pub(super) const SIZES: [u64; 4] = [1 << 21, 3 << 20, 19 << 18, 3840 * 2160];

/// The cells of the light cache, and how many of them get new light at most.
pub(super) const CELLS: u64 = 1 << 19;
pub(super) const CELLS_LIT: u64 = 1 << 17;
/// Places that are known by where their light comes from.
pub(super) const HINTS: u64 = 1 << 14;
/// The rays of a frame for each pixel: 8 bytes each, and as much for what they find.
pub(super) const RAYS: u64 = 2;

/// The bytes of all of it: `OFF_END` of `shared.hlsli`.
pub(super) const fn size_for(pixels: u64) -> u64 {
    const HEAD: u64 = 98304;
    // The marks of tiles, clouds, the sky for mirrors, clips, the haze, the grid of lamps and the lamps taken over.
    const SMALL: u64 = 8192 + 256 * 256 * 8 + 256 * 256 * 8 + 512 * 256 + (64 + 64 * 36 * 24 * 16) + (48 * 48 * 12 * 64 + 4160);
    let surfaces = pixels * 40 + pixels / 16 + SMALL + pixels * 56;
    let cache = 256 + CELLS * 56 + CELLS_LIT * 4;
    let rays = 64 + RAYS * pixels * 16 + pixels * 4;
    let hints = HINTS * (16 + 512 + 512 + 32 + 4 + 8);
    // What each small square of the picture remembers: its lamps, and the light that bounces on it; then the lamps, close together, and where water lies.
    let known = 256 + pixels / 4 * 16 + 16384 * 16 + pixels / 4 * 3 + 49152 + 35072 + 133120 + pixels * 4;
    let glass = 256 + pixels * 36 + pixels / 4 + 16384 + 4096;
    let rises = 16 + pixels / 4 + 16384;
    let water = 256 + pixels * 16;
    // By how much the trees lean in the wind; the lamps far off.
    let sways = 32 * 32 * 256;
    let far = 144 + 512 * (32 + 384) + 64 + 2 * (16384 * 256 + 32768 * 80);
    HEAD + surfaces + cache + rays + hints + known + glass + rises + water + sways + far
}

/// How many pixels a picture takes: whole groups of 8 x 8.
pub(super) fn pixels([w, h]: [u32; 2]) -> u64 {
    u64::from(w.div_ceil(8)) * u64::from(h.div_ceil(8)) * 64
}

/// What there is room for with 8 GB: 3440 x 1440 with DLSS Quality, not 4K with DLSS Balanced.
const MODEST: u64 = 5 << 19;
/// What a card needs for more: 12 GB, of which a little less can be had. With less, ours and all that the game holds for such a picture would go back
/// and forth.
const AMPLE: u64 = 11 << 30;
/// The native 4K buffer alone takes over 1.5 GiB. Reserve it for 16 GB cards and up, allowing for memory the driver keeps.
const UHD_MEMORY: u64 = 15 << 30;

/// Which of [`SIZES`] a picture takes on a card with so much memory, or what to tell the player.
pub(super) fn room(picture: [u32; 2], memory: u64) -> Result<usize, &'static str> {
    let asked = pixels(picture);
    match SIZES.iter().position(|most| asked <= *most) {
        None => Err("The picture is too large: a lower DLSS mode or resolution helps"),
        Some(3) if memory < UHD_MEMORY => Err("This picture needs a card with 16 GB: a lower DLSS mode helps"),
        Some(_) if asked > MODEST && memory < AMPLE => Err("This picture needs a card with 12 GB: a lower DLSS mode helps"),
        Some(level) => Ok(level),
    }
}

/// The buffer and the memory it lies in, which has to live as long.
pub(super) struct World {
    pub(super) buffer: ID3D12Resource,
    /// Its address on the card, which stays: each pass of ours is given it.
    pub(super) at: u64,
    _heap: ID3D12Heap,
}

/// So much is free beside it when it is made, for the pictures of Ray Reconstruction and what the game takes meanwhile.
const SPARE: u64 = 256 << 20;
/// So much will do, if the game makes no more room within so long. (On a card of 8 GB it keeps what it has at a few hundred MiB from the end.)
const NARROW: u64 = 64 << 20;
const HOPES: Duration = Duration::from_millis(1500);
/// So long the game gets to make room.
const PATIENCE: Duration = Duration::from_secs(6);

/// Whether that many bytes fit in what Windows gives, with some to spare, after so long a wait.
fn fits(bytes: u64, [used, room]: [u64; 2], waited: Duration) -> bool {
    used + bytes + if waited < HOPES { SPARE } else { NARROW } <= room
}

/// Makes the buffer, in the card's own memory. For a thread that may wait.
///
/// The game fills the card with textures it may want again. A buffer that is made then lies in ordinary memory, and stays there: each of our programs
/// took thirty times as long, and a frame 0.6 seconds. So the textures nobody shows go first ([`limit::ask`]), and it counts most before it has a place.
pub(super) fn made(device: &ID3D12Device, bytes: u64, given_up: &dyn Fn() -> bool) -> Result<World, String> {
    struct Asked;
    impl Drop for Asked {
        fn drop(&mut self) {
            limit::ask(0);
        }
    }
    let began = Instant::now();
    let there = || card::given().is_none_or(|now| fits(bytes, now, began.elapsed()));
    if !there() {
        limit::ask(bytes + SPARE);
        let _asked = Asked;
        while !there() && began.elapsed() < PATIENCE && !given_up() {
            std::thread::sleep(Duration::from_millis(50));
        }
        let [used, room] = card::given().unwrap_or_default().map(|b| b >> 20);
        tracing::info!("VIPT: {} MiB are wanted on the card: {used} of {room} in use after {} ms", bytes >> 20, began.elapsed().as_millis());
    }
    if given_up() {
        return Err("nobody wants it any more".into());
    }
    const PIECE: u64 = D3D12_DEFAULT_RESOURCE_PLACEMENT_ALIGNMENT as u64;
    let heap = D3D12_HEAP_DESC {
        SizeInBytes: bytes.next_multiple_of(PIECE),
        Properties: D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() },
        Alignment: PIECE,
        Flags: D3D12_HEAP_FLAG_ALLOW_ONLY_BUFFERS | D3D12_HEAP_FLAG_CREATE_NOT_RESIDENT,
    };
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: bytes,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let (mut memory, mut buffer) = (None::<ID3D12Heap>, None::<ID3D12Resource>);
    // SAFETY: plain creations; the heap has its place before anything is said to lie in it.
    unsafe {
        device.CreateHeap(&heap, &mut memory).map_err(err("memory for paths"))?;
        let heap = memory.ok_or("no memory for paths")?;
        card::stays(device, &heap, true);
        device.MakeResident(&[Some(heap.cast().map_err(err("memory for paths"))?)]).map_err(err("a place on the card for paths"))?;
        device.CreatePlacedResource(&heap, 0, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut buffer).map_err(err("the buffer of paths"))?;
        let buffer = buffer.ok_or("no buffer of paths")?;
        // (A name for whoever looks at a capture.)
        let _ = buffer.SetName(windows::core::w!("VIPT's world"));
        let at = buffer.GetGPUVirtualAddress();
        Ok(World { buffer, at, _heap: heap })
    }
}

/// Groups of 8 x 8 that cover a picture of that size.
pub(super) fn cover([w, h]: [u32; 2]) -> [u32; 2] {
    [w.div_ceil(8), h.div_ceil(8)]
}

/// The usual pictures of a level, and `now`, which may be wider than any of them (screens of 32:9).
pub(super) fn most(level: usize, now: [u32; 2]) -> [u32; 2] {
    let usual: [u32; 2] = match level {
        0 => [320, 180],
        1 | 2 => [480, 208],
        _ => cover([3840, 2160]),
    };
    let now = if pixels(now) <= SIZES[level] { cover(now) } else { [0; 2] };
    [usual[0].max(now[0]), usual[1].max(now[1])]
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    pub(in crate::render::vipt) fn standard_offset(name: &str) -> u64 {
        values::of(include_str!("../../../shaders/vipt/shared.hlsli"), "", name)
    }

    const GB: u64 = 1 << 30;

    #[test]
    fn it_is_made_when_it_fits_with_some_to_spare() {
        let bytes = size_for(SIZES[0]);
        let at_once = Duration::ZERO;
        assert!(!fits(bytes, [6301 << 20, 6877 << 20], at_once) && fits(bytes, [6100 << 20, 6877 << 20], at_once));
        assert!(!fits(bytes, [0, bytes + SPARE - 1], at_once) && fits(bytes, [0, bytes + SPARE], at_once));
        // As it was on a card of 8 GB, where the game made no more room in many seconds.
        assert!(!fits(bytes, [6334 << 20, 6906 << 20], at_once) && fits(bytes, [6334 << 20, 6906 << 20], HOPES));
        assert!(!fits(bytes, [0, bytes + NARROW - 1], PATIENCE), "never without any");
    }

    /// `OFF_END` as the sources add it up, line by line: a change there that is not made here is an access past the end of the buffer.
    #[test]
    fn the_memory_is_as_long_as_the_programs_say() {
        let text = include_str!("../../../shaders/vipt/shared.hlsli");
        for (level, pixels) in SIZES.into_iter().enumerate() {
            let defines = ["", "WIDE", "LARGE", "UHD"][level];
            let end = values::of(text, defines, "OFF_END");
            assert_eq!(end, size_for(pixels), "{defines}");
            assert_eq!(values::of(text, defines, "PIXELS"), pixels);
            assert_eq!(values::of(text, defines, "RAYS"), RAYS * pixels);
            // stages.hlsl packs the pixel into ray.x and the first ray into the low bits of OFF_THRU.
            assert!(pixels <= 1 << 23 && RAYS * pixels <= 1 << 24);
            assert!(end < 1 << 31);
        }
        let numbers = [("CELLS", CELLS), ("TODO_MAX", CELLS_LIT), ("HINTS", HINTS)];
        numbers.iter().for_each(|(name, value)| assert_eq!(values::of(text, "", name), *value, "{name}"));
    }

    /// Between cellsAim and cellsSettle, shade can send every cell ray to shadeHeavy, then on to goOn.
    #[test]
    fn cell_origins_and_weights_survive_the_ray_lists() {
        let source = concat!(include_str!("../../../shaders/vipt/shared.hlsli"), "\n", include_str!("../../../shaders/vipt/stages.hlsl"));
        for defines in ["", "WIDE", "LARGE"] {
            let at = |name| values::of(source, defines, name);
            let list = CELLS_LIT * at("CELL_RAYS") * 4;
            let heavy_end = at("OFF_HEAVY") + 4;
            let from = at("OFF_FROM");
            let end = at("OFF_FIRST") + CELLS_LIT * 8; // first ray and packed hint
            assert!(at("OFF_LEAVES") + list <= heavy_end - list);
            assert!(heavy_end <= at("OFF_GOING"));
            assert!(from + CELLS_LIT * 16 <= at("OFF_FIRST"));
            assert!(at("OFF_GOING") + list <= from && end <= at("OFF_THRU"), "{defines}: cell data {from}..{end} overlaps ray scratch");
        }
    }

    #[test]
    fn every_picture_is_covered_or_refused() {
        let screens = [[1920, 1080], [2560, 1080], [2560, 1440], [3440, 1440], [3840, 1600], [3840, 2160], [5120, 1440], [5120, 2160], [1080, 1920], [1440, 2560]];
        for screen in screens {
            for part in [1.0, 0.77, 2.0 / 3.0, 0.58, 0.5, 1.0 / 3.0] {
                let size = screen.map(|n| (n as f32 * part).round() as u32);
                match room(size, 24 * GB) {
                    Ok(level) => {
                        let [w, h] = cover(size);
                        assert!(w * 8 >= size[0] && h * 8 >= size[1] && u64::from(w * h) * 64 <= SIZES[level], "{size:?} by {w} x {h}");
                    }
                    Err(_) => assert!(pixels(size) > *SIZES.last().unwrap(), "{size:?}"),
                }
            }
        }
        // 2560 x 1440 and 3440 x 1440 with DLSS Quality are for every card, 4K with DLSS Performance too.
        for size in [[1707, 960], [2293, 960], [1920, 1080]] {
            assert!(room(size, 8 * GB - (200 << 20)).is_ok(), "{size:?}");
        }
        // 4K with DLSS Balanced and Quality, 2560 x 1440 without upscaling: 12 GB, as those cards say it.
        for size in [[2227, 1253], [2560, 1440]] {
            assert!(room(size, 10 * GB).is_err());
            assert!(room(size, 12 * GB - (300 << 20)).is_ok());
        }
    }

    #[test]
    fn native_4k_has_its_own_memory_limit() {
        let native = [3840, 2160];
        // The old ceilings still apply, even one 8-pixel row beyond each limit.
        assert_eq!(room([2560, 1024], 8 * GB), Ok(1));
        assert!(room([2560, 1032], 8 * GB).is_err());
        assert_eq!(room([2432, 2048], 12 * GB), Ok(2));
        assert!(room([2432, 2056], 12 * GB).is_err());
        for memory in [0, 8 * GB, 10 * GB, 12 * GB, 15 * GB - 1] {
            for size in [[3840, 1440], native] {
                assert!(room(size, memory).is_err_and(|why| why.contains("16 GB")));
            }
        }
        // The previous largest layout is still used on 12 GB cards and for upscaled 4K.
        for memory in [12 * GB, 32 * GB] {
            assert_eq!(room([3440, 1440], memory), Ok(2));
            assert_eq!(room([2960, 1664], memory), Ok(2));
        }
        assert_eq!(most(3, [0, 0]), cover(native));
        for memory in [15 * GB, 16 * GB - (300 << 20), 24 * GB, 32187 << 20] {
            assert_eq!(room(native, memory), Ok(3));
            assert!(room([3841, 2160], memory).is_err());
            assert!(room([3840, 2161], memory).is_err());
        }
    }

    /// The numbers a header defines, worked out as the compiler would.
    pub(in super::super) mod values {
        use std::collections::HashMap;

        pub fn of(text: &str, defined: &str, name: &str) -> u64 {
            let mut all: HashMap<String, String> = HashMap::from([(defined.to_owned(), String::new())]);
            // Which `#if` one is in, whether one of its parts was taken, and whether this one is.
            let mut within: Vec<[bool; 2]> = Vec::new();
            for line in text.lines() {
                let line = line.split("//").next().unwrap().trim();
                let here = within.iter().all(|w| w[1]);
                let known = |what: &str| all.contains_key(what.trim());
                if let Some(what) = line.strip_prefix("#ifdef ") {
                    let is = known(what);
                    within.push([is; 2]);
                } else if let Some(what) = line.strip_prefix("#ifndef ") {
                    let is = !known(what);
                    within.push([is; 2]);
                } else if let Some(what) = line.strip_prefix("#if defined(") {
                    let is = known(what.trim_end_matches(')'));
                    within.push([is; 2]);
                } else if line.starts_with("#if ") {
                    within.push([true, false]);
                } else if let Some(what) = line.strip_prefix("#elif defined(") {
                    let is = known(what.trim_end_matches(')'));
                    let of = within.last_mut().unwrap();
                    *of = [of[0] || is, is && !of[0]];
                } else if line.starts_with("#else") {
                    let of = within.last_mut().unwrap();
                    *of = [true, !of[0]];
                } else if line.starts_with("#endif") {
                    within.pop();
                } else if let Some(rest) = line.strip_prefix("#define ").filter(|_| here) {
                    let (name, value) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
                    all.insert(name.to_owned(), value.trim().to_owned());
                }
            }
            value(&all, name)
        }

        fn value(all: &HashMap<String, String>, name: &str) -> u64 {
            let text = all.get(name).unwrap_or_else(|| panic!("{name} is not defined"));
            let mut words = Vec::new();
            let mut chars = text.chars().peekable();
            while let Some(&c) = chars.peek() {
                if c.is_whitespace() {
                    chars.next();
                } else if c.is_alphanumeric() || c == '_' {
                    let mut word = String::new();
                    while let Some(&c) = chars.peek().filter(|c| c.is_alphanumeric() || **c == '_') {
                        word.push(c);
                        chars.next();
                    }
                    words.push(word);
                } else {
                    words.push(c.to_string());
                    chars.next();
                }
            }
            let mut at = 0;
            let sum = sum(all, &words, &mut at);
            assert_eq!(at, words.len(), "{name}: {text}");
            sum
        }

        fn sum(all: &HashMap<String, String>, words: &[String], at: &mut usize) -> u64 {
            let mut left = product(all, words, at);
            while let Some(sign @ ("+" | "-")) = words.get(*at).map(String::as_str) {
                *at += 1;
                let right = product(all, words, at);
                left = if sign == "+" { left + right } else { left - right };
            }
            left
        }

        fn product(all: &HashMap<String, String>, words: &[String], at: &mut usize) -> u64 {
            let mut left = one(all, words, at);
            while let Some(sign @ ("*" | "/")) = words.get(*at).map(String::as_str) {
                *at += 1;
                let right = one(all, words, at);
                left = if sign == "*" { left * right } else { left / right };
            }
            left
        }

        fn one(all: &HashMap<String, String>, words: &[String], at: &mut usize) -> u64 {
            let word = &words[*at];
            *at += 1;
            if word == "(" {
                let inside = sum(all, words, at);
                assert_eq!(words[*at], ")");
                *at += 1;
                return inside;
            }
            let number = word.trim_end_matches('u');
            match number.strip_prefix("0x") {
                Some(hex) => u64::from_str_radix(hex, 16).unwrap(),
                None => number.parse().unwrap_or_else(|_| value(all, word)),
            }
        }
    }
}
