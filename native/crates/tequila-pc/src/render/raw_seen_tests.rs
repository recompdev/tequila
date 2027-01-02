//! The picture for mirrors on the card: it stands still while what is drawn shakes.
use super::super::testgpu::{Gpu, committed};
use super::*;

const SIZE: [u32; 2] = [32, 24];
const FORMAT: DXGI_FORMAT = DXGI_FORMAT_R32G32B32A32_FLOAT;
const PITCH: u32 = SIZE[0] * 16;
/// There is one steady picture for all.
static ONE: Mutex<()> = Mutex::new(());

fn buffer(gpu: &Gpu, bytes: u64) -> ID3D12Resource {
    committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE)
}

fn fill(gpu: &Gpu, to: &ID3D12Resource, texel: impl Fn(f32, f32) -> [f32; 4]) {
    let from = buffer(gpu, u64::from(PITCH * SIZE[1]));
    let all = (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y)));
    let bytes: Vec<u8> = all.flat_map(|(x, y)| texel(x as f32 + 0.5, y as f32 + 0.5)).flat_map(f32::to_le_bytes).collect();
    gpu.write_buffer(&from, 0, &bytes);
    gpu.copy_rows(to, &from, FORMAT, SIZE, PITCH, true);
}

/// The red of a picture of halves.
fn reds(gpu: &Gpu, of: &ID3D12Resource) -> Vec<f32> {
    let to = buffer(gpu, 256 * u64::from(SIZE[1]));
    gpu.copy_rows(of, &to, STEADY, SIZE, 256, false);
    let half = |b: &[u8]| {
        let h = u32::from(u16::from_le_bytes([b[0], b[1]]));
        if h & 0x7c00 == 0 { (h & 0x3ff) as f32 / 16_777_216.0 } else { f32::from_bits(((h & 0x7fff) << 13) + 0x3800_0000) }
    };
    gpu.read_buffer(&to, 0, 256 * u64::from(SIZE[1])).chunks_exact(8).map(half).collect()
}

/// Two steps of light: one across, one down, with nothing between.
fn scene(x: f32, y: f32) -> f32 {
    if x > 13.3 { 4.0 } else if y > 9.6 { 1.0 } else { 0.1 }
}

fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut r) = (1.0, 0.0);
    while i > 0 {
        f /= base as f32;
        r += f * (i % base) as f32;
        i /= base;
    }
    r
}

#[test]
fn the_camera_says_by_how_much_the_picture_is_moved() {
    // From the world to the camera: turned by some angle about two axes; then the picture's matrix with a shift.
    let ((s, c), (t, d)) = (0.7f32.sin_cos(), 0.3f32.sin_cos());
    let axes = [[c, 0.0, -s], [s * t, d, c * t], [s * d, -t, c * d]];
    let (p, shift) = ([1.2f32, 2.1], [0.0007f32, -0.0004]);
    let rows: [[f32; 4]; 3] = std::array::from_fn(|i| {
        let [x, y, z] = axes.map(|a| a[i]);
        [x * p[0] + z * shift[0], y * p[1] + z * shift[1], 0.0, -z]
    });
    // (As `View::moved` has it: -0.5 across, 0.5 down.)
    let by = moved(&rows, [1488, 832]).unwrap();
    assert!((by[0] - shift[0] * 1488.0 * -0.5).abs() < 1e-3 && (by[1] - shift[1] * 832.0 * 0.5).abs() < 1e-3, "{by:?}");
    assert_eq!(moved(&[[0.0; 4]; 3], [1488, 832]), None);
    assert_eq!(moved(&[[f32::NAN; 4]; 3], [1488, 832]), None);
}

#[test]
fn what_stands_still_stays_where_it_is_while_the_drawn_picture_shakes() {
    let Some(gpu) = Gpu::get() else { return };
    let _one = held(&ONE);
    let device = &gpu.device;
    make_passes(device).unwrap();
    let [color, vectors, depth] = [(); 3].map(|_| texture(device, SIZE, FORMAT).unwrap());
    fill(&gpu, &vectors, |_, _| [0.0; 4]);
    fill(&gpu, &depth, |_, _| [0.5; 4]);
    let scales = buffer(&gpu, 16);
    gpu.write_buffer(&scales, 0, &[0.5f32, 4.0, 0.0, 0.0].iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>());
    let shown = texture(device, SIZE, STEADY).unwrap();
    let mut seen: Vec<Vec<f32>> = Vec::new();
    // What the engine's program finds if it looks a place up where the frame draws it.
    let look = |all: &[f32], x: f32, y: f32| {
        let (x, y) = (x - 0.5, y - 0.5);
        let (i, j, f, g) = (x.floor(), y.floor(), x.fract(), y.fract());
        let at = |a: f32, b: f32| all[(b as u32 * SIZE[0] + a as u32) as usize];
        (at(i, j) * (1.0 - f) + at(i + 1.0, j) * f) * (1.0 - g) + (at(i, j + 1.0) * (1.0 - f) + at(i + 1.0, j + 1.0) * f) * g
    };
    let mut raw: Vec<f32> = Vec::new();
    for n in 0..96u32 {
        let jitter = |n: u32| [halton(n % 32 + 1, 2) - 0.5, halton(n % 32 + 1, 3) - 0.5];
        let (now, next) = (jitter(n), jitter(n + 1));
        fill(&gpu, &color, |x, y| [scene(x - now[0], y - now[1]); 4]);
        let frame = 1000 + u64::from(n);
        let drawn = Drawn {
            color: (&color, FORMAT), vectors: (&vectors, FORMAT), depth: (&depth, FORMAT), size: SIZE, jitter: now, vectors_scale: [1.0; 2],
            bright: 1.0, inverted: true, reset: false, frame, source: 7,
        };
        gpu.run(|list| keep(device, &Batch::new(list), &drawn).unwrap());
        let steady = {
            let all = held(&ALL);
            let p = all.pictures.as_ref().unwrap();
            assert_eq!(p.of, Some(Of { frame, source: 7, bright: 1.0 }));
            p.steady.clone()
        };
        gpu.run(|list| {
            let mut all = held(&ALL);
            let passes = all.passes.as_mut().unwrap();
            turn(list, &shown, Is::Home, Is::Written);
            let words = [SIZE[0], SIZE[1], next[0].to_bits(), next[1].to_bits()];
            // SAFETY: a plain query.
            let at = unsafe { scales.GetGPUVirtualAddress() };
            passes.show.run_with(device, &Batch::new(list), &words, &[Some((&steady, STEADY))], &[(&shown, STEADY)], &[at], SIZE.map(|n| n.div_ceil(8)));
            turn(list, &shown, Is::Written, Is::Home);
        });
        if n >= 64 {
            let all = reds(&gpu, &shown);
            let places = [[13.0, 18.0], [13.5, 5.0], [6.0, 9.5], [6.0, 10.0], [25.0, 15.0], [4.0, 4.0]];
            seen.push(places.iter().map(|p| look(&all, p[0] + next[0], p[1] + next[1])).collect());
            // (The old way: the drawn picture, looked up with the next one's shift.)
            raw.push(if (13.0 + next[0] - now[0]) > 13.3 { 8.0 } else { 2.0 });
        }
    }
    let sway = |all: &mut dyn Iterator<Item = f32>| {
        let (least, most) = all.fold((f32::MAX, f32::MIN), |(a, b), v| (a.min(v), b.max(v)));
        most - least
    };
    let old = sway(&mut raw.iter().copied());
    for i in 0..seen[0].len() {
        let new = sway(&mut seen.iter().map(|s| s[i]));
        eprintln!("place {i}: sways {new:.3}, at first {:.3}; the drawn picture {old:.3}", seen[0][i]);
        assert!(new < 0.2 * old, "place {i}: {new}");
    }
    // Far from edges the light is what it was, as the engine scales it (0.5 * 4).
    let last = seen.last().unwrap();
    assert!((last[4] - 8.0).abs() < 0.05 && (last[5] - 0.2).abs() < 0.01, "{last:?}");
    // A gap or a cut begins anew: the first picture is taken as it is.
    fill(&gpu, &color, |_, _| [2.0; 4]);
    let drawn = Drawn {
        color: (&color, FORMAT), vectors: (&vectors, FORMAT), depth: (&depth, FORMAT), size: SIZE, jitter: [0.0; 2], vectors_scale: [1.0; 2],
        bright: 1.0, inverted: true, reset: false, frame: 5000, source: 7,
    };
    gpu.run(|list| keep(device, &Batch::new(list), &drawn).unwrap());
    let steady = held(&ALL).pictures.as_ref().unwrap().steady.clone();
    assert!(reds(&gpu, &steady).iter().all(|v| (v - 2.0).abs() < 0.01));
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

#[test]
fn what_moves_is_where_it_was_drawn_last_also_when_it_starts_and_stops() {
    let Some(gpu) = Gpu::get() else { return };
    let _one = held(&ONE);
    let device = &gpu.device;
    make_passes(device).unwrap();
    let [color, vectors, depth] = [(); 3].map(|_| texture(device, SIZE, FORMAT).unwrap());
    fill(&gpu, &depth, |_, _| [0.5; 4]);
    // An edge that stands, goes, and stops at once. The numbers of frames are now and then one off, as when two frames are recorded beside each other.
    let mut edge = 4.0f32;
    let way = |n: u32| match n { 20..26 => 3.0, 40..44 => -2.5, _ => 0.0 };
    for n in 0..60u32 {
        edge += way(n);
        let now = [halton(n % 32 + 1, 2) - 0.5, halton(n % 32 + 1, 3) - 0.5];
        fill(&gpu, &color, |x, _| [if x - now[0] > edge { 4.0 } else { 1.0 }; 4]);
        fill(&gpu, &vectors, |_, _| [-way(n), 0.0, 0.0, 0.0]);
        let drawn = Drawn {
            color: (&color, FORMAT), vectors: (&vectors, FORMAT), depth: (&depth, FORMAT), size: SIZE, jitter: now, vectors_scale: [1.0; 2],
            bright: 1.0, inverted: true, reset: false, frame: 9000 + u64::from(n - n % 3 / 2), source: 7,
        };
        gpu.run(|list| keep(device, &Batch::new(list), &drawn).unwrap());
        let steady = held(&ALL).pictures.as_ref().unwrap().steady.clone();
        let all = reds(&gpu, &steady);
        let row = &all[(12 * SIZE[0]) as usize..(13 * SIZE[0]) as usize];
        // Where it goes over from one to the other.
        let over = (1..row.len()).find(|&i| row[i] >= 2.5).unwrap();
        let at = over as f32 - 0.5 + (2.5 - row[over - 1]) / (row[over] - row[over - 1]);
        assert!((at - edge).abs() < 0.6, "picture {n}: at {at:.2} for {edge:.2}");
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}
