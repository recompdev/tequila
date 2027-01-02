//! What Ray Reconstruction is told of the surfaces where the light is ours (`shaders/vipt/guides.hlsl`): how far our mirrored rays went, the varnish of
//! paint and wet things, sheen, the sun's shadows in water. It reads the guides [`rr::guides`](super::super::rr) made and writes others, so those stay as
//! they are; behind that, in the same list, on the engine's queue. (NVIDIA's call may run beside the next frame, which writes the memory of the paths.)
use std::ffi::CStr;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Instant;

use windows::Win32::Graphics::Direct3D12::{ID3D12Device, ID3D12Resource};
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::passes::{Batch, Is, Pass, plain, texture, turn_batch};
use super::super::rr::View;
use super::{HERE, Leaves, Recording, held, is_shared, programs, settings, world};

const READ: usize = 7;
const WRITTEN: usize = 8;
const WORDS: usize = 16;
const FULL: DXGI_FORMAT = DXGI_FORMAT_R16G16B16A16_FLOAT;

/// Ours, by the register each is written at: the name the library knows it by, and its format.
const OUTPUTS: [(&CStr, DXGI_FORMAT); WRITTEN] = [
    (c"DLSS.Input.DiffuseAlbedo", FULL),
    (c"DLSS.Input.SpecularAlbedo", FULL),
    (c"GBuffer.Normals", FULL),
    (c"GBuffer.Roughness", DXGI_FORMAT_R16_FLOAT),
    (c"DLSSD.SpecularHitDistance", DXGI_FORMAT_R16_FLOAT),
    (c"DLSS.Input.Bias.Current.Color.Mask", DXGI_FORMAT_R8_UNORM),
    (c"Color", FULL),
    (c"DLSSD.ResponsivityMask", DXGI_FORMAT_R16_FLOAT),
];
const ROUGHNESS: usize = 3;
const MASK: usize = 5;
const COLOUR: usize = 6;
const DROWNS: u32 = 16;
/// How little it is to go by earlier frames. Only ours say so: where they do not, nothing may be left of it.
pub(in crate::render) const RESPONSE: &CStr = OUTPUTS[7].0;

/// What the engine's picture has for them.
pub(in crate::render) struct Given<'a> {
    /// Colours, what is mirrored head on, normals with how rough it is, how far the engine's rays went.
    pub(in crate::render) guides: [&'a ID3D12Resource; 4],
    /// The points whose earlier frames count for little.
    pub(in crate::render) mask: Option<&'a ID3D12Resource>,
    pub(in crate::render) colour: &'a ID3D12Resource,
    pub(in crate::render) view: Option<&'a View>,
}

pub(super) struct Made {
    /// Which of [`world::SIZES`] the program is for.
    level: usize,
    pass: Pass,
    size: [u32; 2],
    /// (Shared with [`Told`]: the library reads them in a list that is begun later.)
    textures: Arc<[ID3D12Resource; WRITTEN]>,
}
// SAFETY: D3D12's objects are free-threaded.
unsafe impl Send for Made {}

static MADE: Mutex<Option<Made>> = Mutex::new(None);
static CHARACTER_GUIDES: LazyLock<bool> = LazyLock::new(|| super::super::dlss_inputs::says("LARP_VIPT_CHARACTER_GUIDES"));
/// What lists on their way may still use, and those that are to come.
static OLD: Mutex<Vec<Leaves<Made>>> = Mutex::new(Vec::new());

fn retire(made: Option<Made>) {
    held(&OLD).extend(made.map(Leaves::new));
}
/// Nobody needs them now.
pub(super) fn leave() {
    retire(held(&MADE).take());
}
/// Lets go of what the card is through with. Whether anything is left.
pub(super) fn frame(through: impl Fn(Instant) -> bool) -> bool {
    let mut old = held(&OLD);
    old.retain_mut(|m| !m.may_go(|m| is_shared(&mut m.textures), Instant::now(), &through));
    !old.is_empty() || held(&MADE).is_some()
}

fn make(device: &ID3D12Device, level: usize, size: [u32; 2]) -> Result<Made, String> {
    let pass = Pass::with_buffers(device, programs::code("guides", level)?, WORDS as u32, READ as u32, WRITTEN as u32, 1)?;
    let textures = OUTPUTS.iter().map(|(_, format)| texture(device, size, *format)).collect::<Result<Vec<_>, _>>()?;
    let textures: [_; WRITTEN] = textures.try_into().map_err(|_| "not as many textures as there are guides")?;
    Ok(Made { level, pass, size, textures: Arc::new(textures) })
}

/// The constants of the program (`Constants` in `guides.hlsl`).
fn words([w, h]: [u32; 2], mask: bool, view: Option<&View>, respect_split: bool, people: bool) -> [u32; WORDS] {
    const HIT: u32 = 1;
    const MASK: u32 = 2;
    const QUICK: u32 = 8;
    const CAMERA: u32 = 64;
    const RESPECT_SPLIT: u32 = 128;
    const PEOPLE: u32 = 1 << 16;
    let part = |v: f32, at: u32| ((v * 255.0) as u32).min(255) << at;
    let mut words = [0u32; WORDS];
    (words[0], words[1]) = (w, h);
    words[2] = HIT | DROWNS | if mask { MASK } else { 0 } | QUICK | part(settings::QUICK, 8) | part(settings::RELIEF, 24);
    if respect_split {
        words[2] |= RESPECT_SPLIT;
    }
    if people {
        words[2] |= PEOPLE;
    }
    let Some(view) = view else { return words };
    let (of_world, clip) = (view.of_world(), view.projection);
    if clip[0][0] > 0.0 && clip[1][1] > 0.0 {
        words[2] |= CAMERA;
        for axis in 0..3 {
            for j in 0..3 {
                words[4 + axis * 4 + j] = of_world[j][axis].to_bits();
            }
        }
        (words[7], words[11]) = (clip[0][0].to_bits(), clip[1][1].to_bits());
    }
    words
}

/// What the library is given in place of what it has.
pub(in crate::render) struct Told {
    pub(in crate::render) names: Vec<(&'static CStr, ID3D12Resource)>,
    pub(in crate::render) colour: ID3D12Resource,
    pub(in crate::render) mask: ID3D12Resource,
    /// Nothing of this goes before the list of the library's call is begun.
    _hold: Arc<[ID3D12Resource; WRITTEN]>,
}

/// Make the overlap decision and record both guide production and NGX evaluation
/// against one publication. Take this before the NGX lock, never between lists.
pub(in crate::render) fn for_picture(frames: u64) -> Option<Recording<'static>> {
    if !super::open() {
        return None;
    }
    HERE.tracer().filter(|_| HERE.runs(frames))
}

/// Records ours into the list that has the engine's guides, where the light of this picture is ours. `None`: it is not, or something is refused; the library keeps
/// what it was told.
///
/// # Safety
/// An open list, with the textures given at home in it.
pub(in crate::render) unsafe fn tell(device: &ID3D12Device, batch: &Batch, tracer: &Recording<'_>, render: [u32; 2], given: &Given) -> Option<Told> {
    let list = batch.list;
    if render.contains(&0) || world::pixels(render) > world::SIZES[tracer.level] {
        return None;
    }
    let mut made = held(&MADE);
    if made.as_ref().is_none_or(|m| m.size != render || m.level != tracer.level) {
        retire(made.take());
        *made = make(device, tracer.level, render).inspect_err(|why| tracing::warn!("VIPT: Ray Reconstruction is not told of its light: {why}")).ok();
    }
    let made = made.as_mut()?;
    // SAFETY: a plain query.
    let seen = |t: &'_ ID3D12Resource| plain(unsafe { t.GetDesc() }.Format);
    let [albedo, specular, normals, hit] = given.guides;
    let reads = [Some(albedo), Some(specular), Some(normals), None, Some(hit), given.mask, Some(given.colour)].map(|t| t.map(|t| (t, seen(t))));
    let writes: [_; WRITTEN] = std::array::from_fn(|i| (&made.textures[i], OUTPUTS[i].1));
    turn_batch(list, &made.textures.each_ref().map(|t| (t, Is::Home, Is::Written)));
    super::tracer::all_is_seen(list);
    // LARP_VIPT_SPLIT_GUIDES=0 restores the full-screen override for comparison.
    static RESPECT_SPLIT: LazyLock<bool> = LazyLock::new(|| super::super::dlss_inputs::says("LARP_VIPT_SPLIT_GUIDES"));
    let words = words(render, given.mask.is_some(), given.view, *RESPECT_SPLIT, *CHARACTER_GUIDES);
    made.pass.run_with(device, batch, &words, &reads, &writes, &[tracer.world_at()], render.map(|s| s.div_ceil(8)));
    turn_batch(list, &made.textures.each_ref().map(|t| (t, Is::Written, Is::Home)));
    HERE.counts.count(&HERE.counts.guides);
    // (How rough it is stands with the normals.)
    let names = (0..WRITTEN).filter(|i| ![ROUGHNESS, MASK, COLOUR].contains(i)).map(|i| (OUTPUTS[i].0, made.textures[i].clone())).collect();
    Some(Told { names, colour: made.textures[COLOUR].clone(), mask: made.textures[MASK].clone(), _hold: made.textures.clone() })
}

#[test]
fn split_keeps_the_engine_s_hit_and_history_until_the_first_vipt_tile() {
    use super::super::testgpu::{Gpu, committed};
    use windows::Win32::Graphics::Direct3D12::*;

    if !programs::there() {
        return;
    }
    let Some(gpu) = Gpu::get() else { return };
    let device = &gpu.device;
    let mut model = D3D12_FEATURE_DATA_SHADER_MODEL { HighestShaderModel: D3D_SHADER_MODEL_6_6 };
    // SAFETY: a shader model query with the matching structure and size.
    let support = unsafe { device.CheckFeatureSupport(D3D12_FEATURE_SHADER_MODEL, (&raw mut model).cast(), size_of_val(&model) as u32) };
    if support.is_err() || model.HighestShaderModel.0 < D3D_SHADER_MODEL_6_6.0 {
        return;
    }
    // Half of 22 is 11, so putGleam starts at x = 8. Use sky normals to
    // exercise the hit and mask paths without needing the material buffers.
    let size = [22, 1];
    let mut made = make(device, 0, size).unwrap();
    let buffer = |bytes| committed(device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
    let row = buffer(256);
    let input = |format, pixel: &[u8]| {
        let t = texture(device, size, format).unwrap();
        gpu.write_buffer(&row, 0, &pixel.repeat(size[0] as usize));
        gpu.copy_rows(&t, &row, format, size, 256, true);
        (t, format)
    };
    let zero = input(FULL, &[0; 8]);
    let bright = input(FULL, &[0, 0x4c, 0, 0x4c, 0, 0x4c, 0, 0x3c]); // 16, 16, 16, 1
    let hit = input(DXGI_FORMAT_R16_FLOAT, &[0, 0x40]); // 2 m
    let mask = input(DXGI_FORMAT_R8_UNORM, &[128]);
    let reads = [Some(&zero), Some(&zero), Some(&zero), None, Some(&hit), Some(&mask), Some(&bright)].map(|t| t.map(|(r, f)| (r, *f)));
    let writes: [_; WRITTEN] = std::array::from_fn(|i| (&made.textures[i], OUTPUTS[i].1));
    let glow = 65536 + world::SIZES[0] * 24; // OFF_GLOW, shared.hlsli
    let paths = buffer(glow + 256);
    gpu.write_buffer(&paths, 16, &size.map(u32::to_le_bytes).concat());
    gpu.write_buffer(&paths, glow, &[0, 0, 0, 0, 0, 0, 0, 0x48].repeat(size[0] as usize)); // 8 m
    let read = |i: usize| {
        gpu.copy_rows(&made.textures[i], &row, OUTPUTS[i].1, size, 256, false);
        gpu.read_buffer(&row, 0, 256)
    };
    for (split, respect, edge) in [(0.5f32, false, 0), (0.5, true, 8), (0.0, true, 0)] {
        gpu.write_buffer(&paths, 108, &split.to_le_bytes());
        let mut constants = words(size, true, None, respect, false);
        constants[2] &= !DROWNS; // No water buffer in this fixture.
        gpu.run(|list| {
            turn_batch(list, &made.textures.each_ref().map(|t| (t, Is::Home, Is::Written)));
            // SAFETY: the header and the complete row of hits are in paths.
            let at = unsafe { paths.GetGPUVirtualAddress() };
            made.pass.run_with(device, &Batch::new(list), &constants, &reads, &writes, &[at], world::cover(size));
            turn_batch(list, &made.textures.each_ref().map(|t| (t, Is::Written, Is::Home)));
        });
        let (hits, bias, response) = (read(4), read(MASK), read(7));
        println!("split={split} respect={respect} hit bytes at x=7,8: {:?}", &hits[14..18]);
        for x in 0..size[0] as usize {
            let expected = if x < edge { (0x4000, 128, false) } else { (0x4800, 0, true) };
            let half = |v: &[u8]| u16::from_le_bytes([v[2 * x], v[2 * x + 1]]);
            assert_eq!((half(&hits), bias[x], half(&response) != 0), expected, "split={split} respect={respect} x={x}");
        }
    }
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Direct3D12::{D3D12_HEAP_TYPE_DEFAULT, D3D12_RESOURCE_FLAG_NONE};

    use super::*;
    use crate::render::testgpu::{Gpu, committed};
    use world::tests::standard_offset;

    #[test]
    fn character_guides_only_change_the_people_flag() {
        for mask in [false, true] {
            let mut old = words([2560, 1440], mask, None, false, false);
            assert_eq!(old[2] & (1 << 16), 0);
            old[2] |= 1 << 16;
            assert_eq!(words([2560, 1440], mask, None, false, true), old);
        }
    }

    #[test]
    fn people_keep_their_albedo_and_have_no_second_mirror() {
        if !programs::there() {
            return;
        }
        let Some(gpu) = Gpu::get() else {
            eprintln!("Skipping the VIPT guide dispatch without a D3D12 device");
            return;
        };
        let device = &gpu.device;
        let size = [8, 8];
        let mut made = make(device, 0, size).unwrap();
        let buffer = |bytes| committed(device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
        let paths = buffer(world::size_for(world::SIZES[0]));
        let write = |at, data: &[u32]| gpu.write_buffer(&paths, at, &data.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
        let one = 1f32.to_bits();
        write(16, &size);
        // Night, one tile with lamps to the right and no sun.
        write(standard_offset("OFF_RISE") + 16, &[0x3c00, 0, 0, 0]);
        // Identical sets of four columns, the first marked as people. The tilted
        // normals catch the light. Columns 1 and 2 also carry wet and velvet layers.
        let pixels = |i| match i % 4 {
            1 => [one, 0x8000_8000, 0, 0x8000_0000],
            2 => [one, 0x8000_aaaa, 0, 0xff00_0000],
            _ => [one, 0x8000_8000, 0, 0],
        };
        write(standard_offset("OFF_FG"), &(0..64).flat_map(pixels).collect::<Vec<_>>());
        write(standard_offset("OFF_STUFF"), &[0, 0, 0x0040_0000, 0].repeat(16));
        let lit = |i| [0x3400_3400, if i % 8 < 4 { 0x3c00_3400 } else { 0x3400 }];
        write(standard_offset("OFF_LIGHT"), &(0..64).flat_map(lit).collect::<Vec<_>>());
        write(standard_offset("OFF_GLOW"), &[0, 0x4000_0000].repeat(64)); // two metres

        const BASE: u16 = 0x3a00; // 0.75 in half precision
        let input = texture(device, size, FULL).unwrap();
        let rows = buffer(256 * 8);
        gpu.write_buffer(&rows, 0, &BASE.to_le_bytes().repeat(128 * 8));
        gpu.copy_rows(&input, &rows, FULL, size, 256, true);
        let reads = [Some((&input, FULL)); READ];
        let writes: [_; WRITTEN] = std::array::from_fn(|i| (&made.textures[i], OUTPUTS[i].1));
        let mut run = |people| {
            let constants = words(size, false, None, false, people);
            gpu.run(|list| {
                turn_batch(list, &made.textures.each_ref().map(|t| (t, Is::Home, Is::Written)));
                // SAFETY: paths holds the standard layout until the dispatch finishes.
                made.pass.run_with(device, &Batch::new(list), &constants, &reads, &writes, &[unsafe { paths.GetGPUVirtualAddress() }], [1, 1]);
                turn_batch(list, &made.textures.each_ref().map(|t| (t, Is::Written, Is::Home)));
            });
            // Read the first row of diffuse red, specular red, roughness and hit distance.
            [(0, 8, 0), (1, 8, 0), (2, 8, 6), (4, 2, 0)].map(|(i, stride, channel)| {
                gpu.copy_rows(&made.textures[i], &rows, OUTPUTS[i].1, size, 256, false);
                let bytes = gpu.read_buffer(&rows, 0, 64);
                std::array::from_fn::<_, 8, _>(|x| {
                    let at = x * stride + channel;
                    u16::from_le_bytes([bytes[at], bytes[at + 1]])
                })
            })
        };
        let old = run(false);
        let new = run(true);
        for (before, after) in old.iter().zip(&new) {
            assert_eq!(before[4..], after[4..]);
        }
        let [albedo, specular, roughness, hit] = new;
        assert!(old[0][0] < BASE && old[0][2] > 0x3c00, "relief pushed the same albedo below its base value and above one");
        assert_ne!(old[1][1], BASE);
        assert_eq!([old[2][1], old[2][2]], [0, 0x3c00]);
        for guide in [albedo, specular, roughness] {
            assert_eq!(guide[..4], [BASE; 4]);
        }
        assert_eq!(hit, [0x4000; 8]);
        assert!(gpu.complaints().is_empty());
    }
}

#[cfg(test)]
#[path = "secondary_tests.rs"]
mod secondary_tests;
