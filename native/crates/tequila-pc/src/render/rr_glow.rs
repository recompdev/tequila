//! What water mirrors with Max Ray Tracing: the light of the few rays that find a lamp is gathered over the frames, where each would flash
//! (`shaders/raw_water.hlsl`).
use super::super::passes::Seen;
use super::*;

const CODE: &[u8] = include_bytes!("../../shaders/raw_water.dxil");
const NUMBERS: usize = 32;
/// Two each, those of before and of now: the glow with its frames, one over how far away it is with the mean square of what each frame gave, and how the
/// water sloped where it was found.
type Kept = [ID3D12Resource; 6];
const GLOW: [DXGI_FORMAT; 3] = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R32G32_FLOAT, DXGI_FORMAT_R32G32B32A32_FLOAT];
/// A glow of so many frames ago is none. (How the camera moved since is known.)
const OLD: u64 = 12;
/// Two pictures of one frame are of one view if they are seen from places so near each other, in metres: the later is that of the next frame, whose
/// lists are recorded before the frame is counted.
const NEAR: f32 = 8.0;

static OURS: Mutex<Option<Pass>> = Mutex::new(None);
static KEPT: Mutex<Cache<[u32; 2], Kept>> = Mutex::new(Cache::new());
static LAST: Mutex<Option<Last>> = Mutex::new(None);

struct Last {
    frame: u64,
    /// The frame of its camera.
    at: u64,
    size: [u32; 2],
    /// Which of the two it is in.
    turn: usize,
    /// The camera it is seen from.
    view: Option<View>,
}

#[derive(Clone, Copy)]
pub(in super::super) struct How {
    /// A ray keeps so many times what is usual around it.
    pub(in super::super) times: f32,
    pub(in super::super) frames: f32,
    pub(in super::super) spread: f32,
    /// How readily a glow of few rays is spread along the reflection.
    pub(in super::super) evenly: f32,
    /// How much the waves of now shape the glow.
    pub(in super::super) waves: f32,
    /// How many times as bright the glow is shown as it is.
    pub(in super::super) gain: f32,
}

/// The engine's pass over the water, as it is told of in [`super::super::raw`].
pub(in super::super) struct Layer<'a> {
    pub(in super::super) samples: Seen<'a>,
    pub(in super::super) owners: Seen<'a>,
    pub(in super::super) writes: [Seen<'a>; 2],
    pub(in super::super) size: [u32; 2],
    pub(in super::super) counted: Option<u64>,
    pub(in super::super) nothing: u64,
}

/// What was kept of the water's surface and rays: its normals and depth; the rays' grid and metres, with their stamp.
struct Water<'a> {
    surface: &'a [ID3D12Resource; 2],
    rays: &'a [ID3D12Resource; 2],
    stamp: u32,
}

/// The camera the glow was last seen from.
pub(super) fn seen_from() -> Option<View> {
    held(&LAST).as_ref().and_then(|l| l.view)
}

pub(super) fn poll(retire: bool, pressure: bool, through: impl Fn(Instant) -> bool) {
    let done = held(&KEPT).poll(retire, pressure, through);
    drop(done);
}

/// Where the glow's cameras came from, for the log.
fn count(told: bool, own: bool, any: bool) {
    static FROM: Mutex<[u32; 4]> = Mutex::new([0; 4]);
    let mut from = held(&FROM);
    from[if told { 0 } else if own { 1 } else if any { 2 } else { 3 }] += 1;
    if from.iter().sum::<u32>() == 600 {
        tracing::info!("Max Ray Tracing: the cameras of 600 frames of the water's glow: {} told, {} the pass's own, {} foreseen, {} none", from[0], from[1], from[2], from[3]);
        *from = [0; 4];
    }
}

/// What did not go as usual, for the log: without this frame's own water, a second picture in a frame, nothing to be had at all.
fn odd(which: usize) {
    static ODD: Mutex<[u32; 3]> = Mutex::new([0; 3]);
    let mut odd = held(&ODD);
    odd[which] += 1;
    let all = odd.iter().sum::<u32>();
    if all == 1 || all.is_multiple_of(300) {
        tracing::info!("Max Ray Tracing: the water's glow so far: {} frames with the water told last, {} told within the frame before, {} without a glow", odd[0], odd[1], odd[2]);
    }
}

/// Writes the layer with its glow. `false`: something is missing, and nothing is written.
pub(in super::super) fn record(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, frame: u64, layer: &Layer, how: How) -> Result<bool, String> {
    let Some((surface, rays, (depth, own, sure))) = reflections::water_now(frame, layer.size) else {
        odd(2);
        return Ok(false);
    };
    if !sure {
        odd(0);
    }
    // The picture's own camera is often told only behind this pass: lists are recorded beside each other. The pass has it too.
    let told = |frame| held(&TOLD).cameras.iter().filter(|c| c.frame == frame && (c.depth == depth || !sure) && c.size == layer.size).max_by_key(|c| (c.depth == depth, c.drawn)).map(|c| c.view);
    // Without either it goes on as it did.
    let view = told(frame).or(own).or_else(|| Some(told(frame.checked_sub(1)?)?.next(&told(frame.checked_sub(2)?)?)));
    count(told(frame).is_some(), own.is_some(), view.is_some());
    let mut last = held(&LAST);
    if let Some(last) = last.as_mut()
        && let Some(right) = told(last.at)
        && last.view.is_some_and(|v| !v.same(&right))
    {
        // By now it is known for sure.
        static WRONG: AtomicU64 = AtomicU64::new(0);
        let n = WRONG.fetch_add(1, Relaxed) + 1;
        if n <= 3 || n.is_multiple_of(1000) {
            let v = last.view.map(|v| v.eye);
            tracing::info!("Max Ray Tracing: the water's glow had another camera than its picture ({n}): {v:?} and not {:?}", right.eye);
        }
        last.view = Some(right);
    }
    let mut view = view;
    if let Some(l) = last.as_ref().filter(|l| l.frame == frame) {
        view = own.or(view);
        let one = view.zip(l.view).is_some_and(|(a, b)| a.alike(&b) && (0..3).all(|i| (a.eye[i] - b.eye[i]).abs() < NEAR));
        odd(if one { 1 } else { 2 });
        if !one {
            return Ok(false); // a second view of this frame
        }
    }
    let mut cache = held(&KEPT);
    let kept = match cache.acquire(|s| *s == layer.size) {
        Some(kept) => kept,
        None => {
            *last = None;
            let [a, b, c, d, e, f] = [0, 1, 2, 0, 1, 2].map(|i: usize| texture(device, layer.size, GLOW[i]));
            cache.install(layer.size, [a?, b?, c?, d?, e?, f?])
        }
    };
    drop(cache);
    let old = last.take().filter(|l| l.size == layer.size && frame.saturating_sub(l.frame) <= OLD);
    let turn = old.as_ref().map_or(0, |l| 1 - l.turn);
    let was = old.as_ref().and_then(|l| l.view);
    let at = if view.is_some() { frame } else { old.as_ref().map_or(frame, |l| l.at) };
    let water = Water { surface: &surface, rays: &rays, stamp: reflections::stamp(frame) };
    run(device, list, layer, &water, &kept, turn, old.is_some(), view.zip(was), how)?;
    // (Without a camera the glow stays where it was, so that it is still seen from that of before.)
    *last = Some(Last { frame, at, size: layer.size, turn, view: view.or(was) });
    Ok(true)
}

#[expect(clippy::too_many_arguments, reason = "all of it is the program's")]
fn run(device: &ID3D12Device, list: &ID3D12GraphicsCommandList7, layer: &Layer, water: &Water, kept: &Kept, turn: usize, before: bool, views: Option<(View, View)>, how: How) -> Result<(), String> {
    let mut ours = held(&OURS);
    if ours.is_none() {
        *ours = Some(Pass::with_buffers(device, CODE, NUMBERS as u32, 9, 5, 1)?);
    }
    let pass = ours.as_mut().ok_or("no program for the water's glow")?;
    let [first, second] = layer.writes;
    let mut words = [0u32; NUMBERS];
    let flags = u32::from(layer.counted.is_some()) | u32::from(before) << 1 | u32::from(views.is_some()) << 2;
    words[..4].copy_from_slice(&[layer.size[0], layer.size[1], (first.0 != second.0).into(), flags]);
    words[4..8].fill(1f32.to_bits());
    if let Some((now, old)) = views {
        let (p, o) = (now.projection, old.projection);
        words[4..10].copy_from_slice(&[p[0][0], p[1][1], o[0][0], o[1][1], p[2][2], p[3][2]].map(f32::to_bits));
        for (row, to) in reflections::relative(&now, &old).iter().zip(words[12..24].chunks_exact_mut(4)) {
            to.copy_from_slice(&row.map(f32::to_bits));
        }
    }
    words[10..12].copy_from_slice(&[how.times, how.frames].map(f32::to_bits));
    words[24..29].copy_from_slice(&[water.stamp, how.spread.to_bits(), how.evenly.to_bits(), how.waves.to_bits(), how.gain.to_bits()]);
    let at = |turn: usize| [0, 1, 2].map(|i| (&kept[3 * turn + i], GLOW[i]));
    let ([glow, far, slope], [new_glow, new_far, new_slope]) = (at(1 - turn), at(turn));
    let reads = [
        Some(layer.samples), Some(layer.owners), Some((&water.surface[1], DXGI_FORMAT_R32_FLOAT)), Some((&water.rays[1], DXGI_FORMAT_R16_FLOAT)),
        Some((&water.rays[0], DXGI_FORMAT_R32G32B32A32_FLOAT)), Some(glow), Some(far),
        Some((&water.surface[0], DXGI_FORMAT_R8G8B8A8_UNORM)), Some(slope),
    ];
    let writes = [first, second, new_glow, new_far, new_slope];
    let mut turned: Vec<_> = writes.iter().map(|w| (w.0, Is::Home, Is::Written)).collect();
    if first.0 == second.0 {
        turned.remove(1);
    }
    turn_batch(list, &turned);
    pass.run_with(device, &Batch::new(list), &words, &reads, &writes, &[layer.counted.unwrap_or(layer.nothing)], layer.size.map(|n| n.div_ceil(8)));
    turned.iter_mut().for_each(|(_, from, to)| std::mem::swap(from, to));
    turn_batch(list, &turned);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::testgpu::{Gpu, committed};

    const SIZE: [u32; 2] = [128, 64];
    const LAMP: f32 = 4000.0;

    thread_local! {
        /// Of so many frames only one is told how far its rays went.
        static TOLD_ONE_OF: std::cell::Cell<usize> = const { std::cell::Cell::new(1) };
    }

    /// A camera at `eye` that is turned by `turn` about the upright axis.
    fn view(turn: f32, eye: [f32; 3]) -> View {
        let (s, c) = turn.sin_cos();
        let turned = [[c, 0.0, s, 0.0], [0.0, 1.0, 0.0, 0.0], [-s, 0.0, c, 0.0], [0.0, 0.0, 0.0, 1.0]];
        let back = std::array::from_fn(|i| std::array::from_fn(|j| turned[j][i]));
        let projection = [[1.0, 0.0, 0.0, 0.0], [0.0, 2.0, 0.0, 0.0], [0.0, 0.0, 0.0, -1.0], [0.0, 0.0, 0.1, 0.0]];
        View { turned, back, eye, jitter: [0.0; 2], projection }
    }

    /// As [`frames_of`] of flat water.
    fn frames(gpu: &Gpu, count: usize, rays_for_one: u32, how: How, view: impl Fn(usize) -> View, lamp: impl Fn(usize, usize) -> bool) -> Vec<Vec<f32>> {
        frames_of(gpu, count, rays_for_one, how, view, lamp, |_, _| 0.0)
    }

    /// A normal as the engine packs it.
    fn packed(n: [f32; 3]) -> [u8; 4] {
        let sum = n.iter().map(|v| v.abs()).sum::<f32>();
        let [x, y] = [n[0], n[1]].map(|v| ((v / sum + 1.0) * 2047.5).round() as u32);
        (x | y << 12).to_le_bytes()
    }

    /// Runs so many frames of water of a quarter, in which one ray of `rays_for_one` finds a lamp where `lamp` says one is mirrored, and that slopes as `slope` says. The light of all frames.
    fn frames_of(gpu: &Gpu, count: usize, rays_for_one: u32, how: How, view: impl Fn(usize) -> View, lamp: impl Fn(usize, usize) -> bool, slope: impl Fn(usize, usize) -> f32) -> Vec<Vec<f32>> {
        let device = &gpu.device;
        let [w, h] = SIZE.map(|n| n as usize);
        let make = |f| texture(device, SIZE, f).unwrap();
        let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, (w * h * 16) as u64, D3D12_RESOURCE_FLAG_NONE);
        let fill = |t: &ID3D12Resource, format, stride: usize, data: &[u8]| {
            gpu.write_buffer(&buffer, 0, data);
            gpu.copy_rows(t, &buffer, format, SIZE, (w * stride) as u32, true);
        };
        let words = DXGI_FORMAT_R32_UINT;
        let [samples, owners, depth, metres] = [DXGI_FORMAT_R32G32B32A32_FLOAT, words, DXGI_FORMAT_R32_FLOAT, DXGI_FORMAT_R32_FLOAT].map(make);
        fill(&owners, words, 4, &0x8000_0000u32.to_le_bytes().repeat(w * h));
        fill(&depth, DXGI_FORMAT_R32_FLOAT, 4, &0.01f32.to_le_bytes().repeat(w * h)); // ten metres
        let _ = metres;
        let hit = make(DXGI_FORMAT_R16_FLOAT);
        // What is mirrored stands on a plane a hundred metres behind the water: to its side a ray goes further.
        let far: Vec<u8> = (0..w * h).flat_map(|i| {
            let [x, y] = [(i % w) as f32 / w as f32, (i / w) as f32 / h as f32].map(|v| v * 2.0 - 1.0);
            let metres = 100.0 * (1.0 + x * x + y * y / 4.0).sqrt();
            let (power, from) = if metres < 128.0 { (0x5400, 64.0) } else { (0x5800, 128.0) };
            (power + ((metres / from - 1.0) * 1024.0).round() as u16).to_le_bytes() // (as a half)
        }).collect();
        fill(&hit, DXGI_FORMAT_R16_FLOAT, 2, &far);
        let grid = texture(device, [64, 1], DXGI_FORMAT_R32G32B32A32_FLOAT).unwrap();
        gpu.write_buffer(&buffer, 0, &[w as f32, h as f32, 7.0, 0.0].map(f32::to_le_bytes).concat().repeat(64));
        gpu.copy_rows(&grid, &buffer, DXGI_FORMAT_R32G32B32A32_FLOAT, [64, 1], 1024, true);
        let rays = [grid, hit];
        let surface = [make(DXGI_FORMAT_R8G8B8A8_UNORM), depth.clone()];
        let kept: Kept = [0, 1, 2, 0, 1, 2].map(|i: usize| make(GLOW[i]));
        let out = make(words);
        let mut state = 1u32;
        let mut random = || {
            state ^= state << 13;
            state ^= state >> 17;
            state ^= state << 5;
            state
        };
        (0..count).map(|n| {
            let light: Vec<u8> = (0..w * h).flat_map(|i| {
                let v = if random() % rays_for_one == 0 && lamp(n, i % w) { LAMP } else { 0.25 };
                [v, v, v, 1.0].map(f32::to_le_bytes).concat()
            }).collect();
            let normals: Vec<u8> = (0..w * h).flat_map(|i| packed([slope(n, i), 0.0, 1.0])).collect();
            fill(&surface[0], DXGI_FORMAT_R8G8B8A8_UNORM, 4, &normals);
            fill(&samples, DXGI_FORMAT_R32G32B32A32_FLOAT, 16, &light);
            let layer = Layer { samples: (&samples, DXGI_FORMAT_R32G32B32A32_FLOAT), owners: (&owners, words), writes: [(&out, words); 2], size: SIZE, counted: None, nothing: unsafe { buffer.GetGPUVirtualAddress() } };
            let water = Water { surface: &surface, rays: &rays, stamp: if n % TOLD_ONE_OF.get() == 0 { 7 } else { 70 } };
            gpu.run(|list| run(device, list, &layer, &water, &kept, n % 2, n > 0, (n > 0).then(|| (view(n), view(n - 1))), how).unwrap());
            gpu.copy_rows(&out, &buffer, words, SIZE, (w * 4) as u32, false);
            gpu.read_buffer(&buffer, 0, (w * h * 4) as u64).chunks_exact(4).map(|b| {
                let word = u32::from_le_bytes(b.try_into().unwrap());
                (word & 511) as f32 * 2f32.powi((word >> 27) as i32 - 24)
            }).collect()
        }).collect()
    }

    /// The mean light in columns `at` of a picture.
    fn mean(picture: &[f32], at: std::ops::Range<usize>) -> f32 {
        let w = SIZE[0] as usize;
        let all: Vec<f32> = picture.iter().enumerate().filter(|(i, _)| at.contains(&(i % w)) && (8..56).contains(&(i / w))).map(|(_, v)| *v).collect();
        all.iter().sum::<f32>() / all.len() as f32
    }

    #[test]
    fn a_lamp_on_water_keeps_its_light_and_does_not_flash() {
        let Some(gpu) = Gpu::get() else { return };
        let how = How { times: 4.0, frames: 24.0, spread: 0.4, evenly: 0.0, waves: 1.0, gain: 1.0 };
        let all = frames(&gpu, 64, 40, how, |_| view(0.0, [0.0; 3]), |_, x| (40..80).contains(&x));
        let light = LAMP / 40.0;
        let last = &all[40..];
        let there = last.iter().map(|p| mean(p, 48..72)).sum::<f32>() / last.len() as f32;
        let beside = last.iter().map(|p| mean(p, 100..120)).sum::<f32>() / last.len() as f32;
        // From one picture to the next, a pixel of the lamp's.
        let step = last.windows(2).flat_map(|p| (0..SIZE[1] as usize).map(move |y| (p[0][y * 128 + 60] - p[1][y * 128 + 60]).abs())).sum::<f32>() / (64 * (last.len() - 1)) as f32;
        println!("light {there} of {light}, beside {beside}, from picture to picture {step}");
        assert!((there / light - 1.0).abs() < 0.15, "{there} of {light}");
        assert!((beside - 0.25).abs() < 0.02, "{beside}");
        assert!(step < 0.06 * light, "{step} of {light}");
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }

    #[test]
    fn few_rays_make_no_spots_on_water() {
        let Some(gpu) = Gpu::get() else { return };
        // How much a place of the lamp's differs from the mean of all, and the light in the lamp's columns and well beside them.
        let run = |rays: u32, evenly: f32| {
            let how = How { times: 4.0, frames: 48.0, spread: 0.2, evenly, waves: 1.0, gain: 1.0 };
            let all = frames(&gpu, 160, rays, how, |_| view(0.0, [0.0; 3]), |_, x| (40..80).contains(&x));
            let last = &all[80..];
            let light = last.iter().map(|p| mean(p, 48..72)).sum::<f32>() / last.len() as f32;
            let beside = last.iter().map(|p| mean(p, 104..120)).sum::<f32>() / last.len() as f32;
            let places = last.iter().step_by(8).flat_map(|p| (8..56).flat_map(move |y| (48..72).map(move |x| p[y * 128 + x])));
            let (sum, count) = places.fold((0.0, 0), |(s, n), v| (s + (v - light).powi(2), n + 1));
            let spots = (sum / count as f32).sqrt() / light;
            println!("one of {rays}, evenly {evenly}: light {light} of {}, beside {beside}, spots {spots}", LAMP / rays as f32);
            (light, beside, spots)
        };
        let (as_before, even) = (run(2000, 0.0), run(2000, 1.0));
        assert!(even.2 < 0.5 * as_before.2, "{even:?} and before {as_before:?}");
        assert!((even.0 / as_before.0 - 1.0).abs() < 0.25 && even.1 < 0.3, "{even:?} and before {as_before:?}");
        // Where many find it nothing is spread further.
        let (as_before, even) = (run(20, 0.0), run(20, 1.0));
        assert!((even.0 / as_before.0 - 1.0).abs() < 0.03 && even.1 - as_before.1 < 0.001 * as_before.0, "{even:?} and before {as_before:?}");
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }

    #[test]
    fn waves_shape_the_glow_on_water() {
        let Some(gpu) = Gpu::get() else { return };
        // Waves of 20 pixels go by, and only where they slope one way does a ray find the lamp.
        let wave = |n: usize, x: usize| 0.15 * ((x as f32 + n as f32 * 0.7) * std::f32::consts::TAU / 20.0).sin();
        let run = |waves: f32| {
            let how = How { times: 4.0, frames: 48.0, spread: 0.0, evenly: 1.5, waves, gain: 1.0 };
            let all = frames_of(&gpu, 150, 60, how, |_| view(0.0, [0.0; 3]), |n, x| wave(n, x) > 0.1, |n, i| wave(n, i % 128));
            let of = |there: &dyn Fn(f32) -> bool| {
                let all: Vec<f32> = all.iter().enumerate().skip(90).flat_map(|(n, p)| (16..112).filter(move |&x| there(wave(n, x))).map(|x| mean(p, x..x + 1)).collect::<Vec<_>>()).collect();
                all.iter().sum::<f32>() / all.len() as f32
            };
            let (facing, away, light) = (of(&|s| s > 0.1), of(&|s| s < -0.05), of(&|_| true));
            println!("waves {waves}: facing {facing}, away {away}, light {light}");
            (facing / away, light)
        };
        let (even, shaped, more) = (run(0.0), run(1.0), run(2.0));
        assert!(even.0 < 1.5 && shaped.0 > 2.5 && more.0 > 2.5, "{even:?}, {shaped:?}, {more:?}");
        assert!((shaped.1 / even.1 - 1.0).abs() < 0.15 && (more.1 / even.1 - 1.0).abs() < 0.2, "{even:?}, {shaped:?}, {more:?}");
        // Shown brighter, only what is a lamp's is: the water beside it stays.
        let beside = |gain: f32| {
            let how = How { times: 4.0, frames: 48.0, spread: 0.0, evenly: 1.5, waves: 2.0, gain };
            let all = frames(&gpu, 120, 40, how, |_| view(0.0, [0.0; 3]), |_, x| (40..80).contains(&x));
            (mean(&all[119], 48..72), mean(&all[119], 104..120))
        };
        let (as_is, twice) = (beside(1.0), beside(2.0));
        println!("as it is {as_is:?}, twice {twice:?}");
        assert!((twice.0 / as_is.0 - 2.0).abs() < 0.1 && (twice.1 - as_is.1).abs() < 0.05, "{as_is:?} and {twice:?}");
        // Slopes that differ from pixel to pixel and picture to picture say nothing, and make no spots.
        let any = |n: usize, i: usize| 0.15 * ((((n * 8192 + i) as u32).wrapping_mul(2654435761) >> 16) as f32 / 32768.0 - 1.0);
        let spots = |waves: f32| {
            let how = How { times: 4.0, frames: 48.0, spread: 0.0, evenly: 1.5, waves, gain: 1.0 };
            let all = frames_of(&gpu, 120, 60, how, |_| view(0.0, [0.0; 3]), |_, _| true, any);
            let light = mean(&all[119], 16..112);
            let off = all[119].iter().map(|v| (v - light).powi(2)).sum::<f32>() / all[119].len() as f32;
            println!("waves {waves}, any slopes: light {light}, spots {}", off.sqrt() / light);
            off.sqrt() / light
        };
        let (even, shaped) = (spots(0.0), spots(2.0));
        assert!(shaped < even + 0.3, "{even} and {shaped}");
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }

    #[test]
    fn a_camera_goes_on_as_it_did() {
        let next = view(0.12, [3.0, 1.0, -2.0]).next(&view(0.1, [2.0, 1.0, -1.0]));
        let should = view(0.14, [4.0, 1.0, -3.0]);
        let far = |a: &Matrix, b: &Matrix| a.iter().flatten().zip(b.iter().flatten()).map(|(a, b)| (a - b).abs()).fold(0.0, f32::max);
        assert!(far(&next.turned, &should.turned) < 1e-5 && far(&next.back, &should.back) < 1e-5 && next.eye == should.eye, "{next:?}");
        assert!(next.alike(&should) && !next.same(&view(0.12, [3.0, 1.0, -2.0])));
        assert!(!next.alike(&view(0.14, [400.0, 1.0, -3.0])));
    }

    /// The camera goes sideways past a lamp that is mirrored a hundred metres away, and most frames are not told how far that is.
    #[test]
    fn the_glow_on_water_knows_how_far_it_is() {
        let Some(gpu) = Gpu::get() else { return };
        let how = How { times: 4.0, frames: 24.0, spread: 0.0, evenly: 0.0, waves: 1.0, gain: 1.0 };
        let centre = |n: usize| 64.0 - 1.5 * (n as f32 - 40.0);
        for one_of in [1, 4] {
            TOLD_ONE_OF.set(one_of);
            let all = frames(&gpu, 48, 40, how, |n| view(0.0, [(n as f32 - 40.0) * 1.5 * 110.0 / 64.0, 0.0, 0.0]), |n, x| (x as f32 + 0.5 - centre(n)).abs() < 8.0);
            TOLD_ONE_OF.set(1);
            let columns: Vec<f32> = (0..128).map(|x| mean(&all[47], x..x + 1) - 0.25).collect();
            let middle = columns.iter().enumerate().map(|(x, v)| (x as f32 + 0.5) * v).sum::<f32>() / columns.iter().sum::<f32>();
            println!("at {middle}, should be at {}, was at {} 16 frames before; one of {one_of} told", centre(47), centre(31));
            assert!((middle - centre(47)).abs() < 4.0, "{middle}");
        }
    }

    #[test]
    fn the_glow_on_water_goes_with_the_camera() {
        let Some(gpu) = Gpu::get() else { return };
        let how = How { times: 4.0, frames: 24.0, spread: 0.0, evenly: 0.0, waves: 1.0, gain: 1.0 };
        // The camera turns by about a pixel and a half in each frame, and what it sees goes the other way.
        let turn = 1.5 / 64.0;
        let centre = |n: usize| 64.0 + 64.0 * ((n as f32 - 30.0) * turn).tan();
        for sign in [1.0, -1.0] {
            let lamp = |n: usize, x: usize| (x as f32 + 0.5 - (64.0 + sign * (centre(n) - 64.0))).abs() < 8.0;
            let all = frames(&gpu, 48, 40, how, |n| view(sign * (n as f32 - 30.0) * turn, [0.0; 3]), lamp);
            let picture = &all[47];
            let columns: Vec<f32> = (0..128).map(|x| mean(picture, x..x + 1) - 0.25).collect();
            let middle = columns.iter().enumerate().map(|(x, v)| (x as f32 + 0.5) * v).sum::<f32>() / columns.iter().sum::<f32>();
            let should = 64.0 + sign * (centre(47) - 64.0);
            println!("at {middle}, should be at {should}, was at {} 16 frames before", 64.0 + sign * (centre(31) - 64.0));
            assert!((middle - should).abs() < 2.0, "{middle} and not {should}");
        }
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }
}
