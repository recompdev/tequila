//! The estimate held against the light that is right: a room whose surfaces send out what we say, with a bright window and somebody in it. From
//! Darner (`render/estimate_light_tests.rs`, GPL-3.0-or-later). They need a card, and pass by without one.
use super::testgpu::{Gpu, committed};
use super::*;

impl Camera {
    fn axes(&self) -> [[f32; 3]; 3] {
        self.axes
    }
    fn eye(&self) -> [f32; 3] {
        self.eye
    }
}
/// As Darner has it.
const PLAIN: Wanted = Wanted {
    share: 1.0, probes: true, keep_new: 0.5, lamp_most: 3.0, reflections: 1.0, own_colour: 0.0, indoors: true, outdoors: true, fill: true, glass: true, glass_sky: 1.0,
    remembers: true, smoke: 1.0, fog: 1.0, dark_rooms: false,
};

const W: u32 = 320;
const H: u32 = 180;
const HALF: [f32; 2] = [0.8, 0.45];
const NEAR: f32 = 0.1;
type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    (0..3).map(|i| a[i] * b[i]).sum()
}
fn along(a: V3, b: V3, t: f32) -> V3 {
    std::array::from_fn(|i| a[i] + b[i] * t)
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    a.map(|v| v / l)
}
fn luminance(c: V3) -> f32 {
    dot(c, [0.2126, 0.7152, 0.0722])
}

const LOW: V3 = [-3.0, -1.0, 0.0];
const HIGH: V3 = [3.0, 7.0, 3.0];
/// A wall into the room, with a way past it on the left: what is behind it sees little of the window.
const WALL: [V3; 2] = [[0.4, 4.9, 0.0], [3.0, 5.1, 3.0]];
/// Somebody: a ball.
const BALL: (V3, f32) = ([0.6, 3.2, 1.2], 0.6);

/// What a ray hits: how far, which way that faces, the light it sends out, and whether it is the ball.
fn hit(from: V3, way: V3) -> (f32, V3, V3, bool) {
    let to = along(from, BALL.0, -1.0);
    let (b, c) = (dot(to, way), dot(to, to) - BALL.1 * BALL.1);
    let root = b * b - c;
    if root > 0.0 && -b - root.sqrt() > 1e-3 {
        let t = -b - root.sqrt();
        return (t, unit(along(along(from, way, t), BALL.0, -1.0)), [0.12, 0.1, 0.08], true);
    }
    let (mut near, mut far, mut side) = (f32::NEG_INFINITY, f32::INFINITY, 0);
    for i in 0..3 {
        let ends = [0, 1].map(|k| (WALL[k][i] - from[i]) / if way[i].abs() > 1e-6 { way[i] } else { 1e-6 });
        if ends[0].min(ends[1]) > near {
            (near, side) = (ends[0].min(ends[1]), i);
        }
        far = far.min(ends[0].max(ends[1]));
    }
    if near > 1e-3 && near < far {
        let mut n = [0.0; 3];
        n[side] = -way[side].signum();
        return (near, n, if way[1] > 0.0 { [0.2, 0.18, 0.15] } else { [0.05, 0.05, 0.05] }, false);
    }
    let (t, axis) = (0..3).filter(|&i| way[i].abs() > 1e-6).map(|i| ((if way[i] > 0.0 { HIGH[i] } else { LOW[i] } - from[i]) / way[i], i)).min_by(|a, b| a.0.total_cmp(&b.0)).unwrap();
    let p = along(from, way, t);
    let mut n = [0.0; 3];
    n[axis] = -way[axis].signum();
    let light = match (axis, way[axis] > 0.0) {
        (0, false) if (2.0..4.5).contains(&p[1]) && (0.8..2.3).contains(&p[2]) => [1.6, 1.8, 2.0],
        (0, false) => [0.3, 0.15, 0.1],
        (0, true) => [0.03, 0.04, 0.08],
        (1, true) => [0.15, 0.15, 0.12],
        (1, false) => [0.03, 0.03, 0.03],
        (_, true) => [0.3, 0.3, 0.3],
        _ => [0.06, 0.05, 0.04],
    };
    (t, n, light, false)
}

/// As a material has it: the ball is not smooth.
fn material(p: V3, n: V3, ball: bool) -> V3 {
    if !ball {
        return n;
    }
    unit(std::array::from_fn(|i| n[i] + 0.35 * (p[(i + 1) % 3] * 40.0).sin()))
}

fn oct24(n: V3) -> u32 {
    let l = n.iter().map(|v| v.abs()).sum::<f32>();
    let [x, y, z] = n.map(|v| v / l);
    let sign = |v: f32| if v >= 0.0 { 1.0 } else { -1.0 };
    let [x, y] = if z >= 0.0 { [x, y] } else { [(1.0 - y.abs()) * sign(x), (1.0 - x.abs()) * sign(y)] };
    let q = |v: f32| ((v + 1.0) * 2047.5).round().clamp(0.0, 4095.0) as u32;
    q(x) | q(y) << 12
}

fn half(v: f32) -> u16 {
    let bits = v.max(0.0).to_bits();
    if v < 6.2e-5 { (v.max(0.0) * 16_777_216.0) as u16 } else { ((bits - 0x3800_0000) >> 13) as u16 }
}

/// Eyes that look level, so many degrees to the left of the room's far end.
fn camera(eye: V3, heading: f32) -> Camera {
    looks(eye, heading, 0.0)
}
/// And so many degrees down.
fn looks(eye: V3, heading: f32, down: f32) -> Camera {
    let ((s, c), (low, level)) = (heading.to_radians().sin_cos(), down.to_radians().sin_cos());
    let [right, up, back] = [[c, s, 0.0], [-s * low, c * low, level], [s * level, -c * level, low]];
    let mut words = [0f32; CAMERA_BYTES / 4];
    for i in 0..3 {
        for (axis, of) in [right, up, back].iter().enumerate() {
            words[4 * i + axis] = of[i];
            words[32 + 4 * axis + i] = of[i];
        }
    }
    (words[15], words[47]) = (1.0, 1.0);
    (words[16], words[21], words[27], words[30]) = (1.0 / HALF[0], 1.0 / HALF[1], -1.0, NEAR);
    words[48..51].copy_from_slice(&eye.map(|v| -v));
    let mut bytes = [0; CAMERA_BYTES];
    bytes.chunks_exact_mut(4).zip(words).for_each(|(b, w)| b.copy_from_slice(&w.to_le_bytes()));
    Camera::of(&bytes).expect("a camera")
}
const EYE: V3 = [-0.3, 0.0, 1.6];

/// One texel of a picture: where it is, which way that and its material face, the way there, and whether it is the ball.
struct Point {
    p: V3,
    n: V3,
    facing: V3,
    way: V3,
    light: V3,
    ball: bool,
    z: f32,
}

fn picture(of: &Camera, [w, h]: [u32; 2]) -> Vec<Point> {
    let ([right, up, back], eye) = (of.axes(), of.eye());
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let ndc = [(x as f32 + 0.5) / w as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / h as f32 * 2.0];
            let way = unit(std::array::from_fn(|i| ndc[0] * HALF[0] * right[i] + ndc[1] * HALF[1] * up[i] - back[i]));
            let (t, n, light, ball) = hit(eye, way);
            let p = along(eye, way, t);
            Point { p, n, facing: material(p, n, ball), way, light, ball, z: -t * dot(way, back) }
        })
        .collect()
}

struct Bench {
    gpu: Gpu,
    passes: Passes,
    heap: ID3D12DescriptorHeap,
    /// The depth, the normals, the light that is sent out, the light that is found, the rays, what is mirrored.
    all: Vec<(ID3D12Resource, DXGI_FORMAT, [u32; 2], u32)>,
}
const DEPTH: usize = 0;
const NORMAL: usize = 1;
const SENT: usize = 2;
const FOUND: usize = 3;
const RAY: usize = 4;
const MIRRORED: usize = 5;

impl Bench {
    fn new() -> Option<Bench> {
        let gpu = Gpu::get()?;
        let passes = Passes::new(&gpu.device, |bytes| Some(committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS))).expect("the programs");
        let whole = [W, H];
        let shapes = [
            (DXGI_FORMAT_R32_FLOAT, whole, 4),
            (DXGI_FORMAT_R8G8B8A8_UNORM, whole, 4),
            (DXGI_FORMAT_R16G16B16A16_FLOAT, whole, 8),
            (DXGI_FORMAT_R32_UINT, whole, 4),
            (DXGI_FORMAT_R32_UINT, whole.map(|s| s / 2), 4),
            (DXGI_FORMAT_R16G16B16A16_FLOAT, whole.map(|s| s / 2), 8),
        ];
        // SAFETY: plain creations on our own device.
        unsafe {
            let heap_of = D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 12, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 };
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&heap_of).unwrap();
            let (at, step) = (heap.GetCPUDescriptorHandleForHeapStart().ptr, gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize);
            let make = |(i, (format, [w, h], bytes)): (usize, (DXGI_FORMAT, [u32; 2], u32))| {
                let writable = !matches!(i, NORMAL);
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
                    Width: w.into(),
                    Height: h,
                    DepthOrArraySize: 1,
                    MipLevels: 1,
                    Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    Flags: if writable { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE },
                    ..Default::default()
                };
                let mut made: Option<ID3D12Resource> = None;
                let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
                gpu.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made).unwrap();
                let made = made.unwrap();
                gpu.device.CreateShaderResourceView(&made, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at + 2 * i * step });
                if writable {
                    gpu.device.CreateUnorderedAccessView(&made, None, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at + (2 * i + 1) * step });
                }
                (made, format, [w, h], bytes)
            };
            let all = shapes.into_iter().enumerate().map(make).collect();
            Some(Bench { gpu, passes, heap, all })
        }
    }

    fn pitch(&self, i: usize) -> u32 {
        (self.all[i].2[0] * self.all[i].3).next_multiple_of(256)
    }

    fn put(&self, i: usize, texel: impl Fn(usize) -> u64) {
        let (texture, format, size, bytes) = &self.all[i];
        let pitch = self.pitch(i);
        let mut rows = vec![0u8; (pitch * size[1]) as usize];
        for y in 0..size[1] {
            for x in 0..size[0] {
                let at = (y * pitch + x * bytes) as usize;
                rows[at..at + *bytes as usize].copy_from_slice(&texel((y * size[0] + x) as usize).to_le_bytes()[..*bytes as usize]);
            }
        }
        let buffer = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
        self.gpu.write_buffer(&buffer, 0, &rows);
        self.gpu.copy_rows(texture, &buffer, *format, *size, pitch, true);
    }

    fn got(&self, i: usize) -> Vec<V3> {
        let (texture, format, size, bytes) = &self.all[i];
        let pitch = self.pitch(i);
        let buffer = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, (pitch * size[1]).into(), D3D12_RESOURCE_FLAG_NONE);
        self.gpu.copy_rows(texture, &buffer, *format, *size, pitch, false);
        let rows = self.gpu.read_buffer(&buffer, 0, (pitch * size[1]).into());
        let texel = |x: u32, y: u32| {
            let b = &rows[(y * pitch + x * bytes) as usize..][..*bytes as usize];
            if *bytes == 4 {
                let v = u32::from_le_bytes(b.try_into().unwrap());
                let by = ((v >> 27) as f32 - 24.0).exp2();
                [0, 9, 18].map(|at| (v >> at & 511) as f32 * by)
            } else {
                [0, 2, 4].map(|at| {
                    let h = u16::from_le_bytes([b[at], b[at + 1]]);
                    if h >> 10 == 0 { f32::from(h) / 16_777_216.0 } else { f32::from_bits((u32::from(h) << 13) + 0x3800_0000) }
                })
            }
        };
        (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (x, y))).map(|(x, y)| texel(x, y)).collect()
    }

    /// The passes with the picture `image` written, and what they read.
    fn run(&self, image: usize, reads: [usize; 2], given: Given, parts: &[Groups]) {
        let texture = &self.all[image].0;
        let turn = |list: &ID3D12GraphicsCommandList7, from, to| {
            let of = D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a borrowed pointer nobody releases.
                pResource: unsafe { std::mem::transmute_copy(texture) },
                Subresource: 0,
                StateBefore: from,
                StateAfter: to,
            };
            let barrier = D3D12_RESOURCE_BARRIER { Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION, Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE, Anonymous: D3D12_RESOURCE_BARRIER_0 { Transition: std::mem::ManuallyDrop::new(of) } };
            // SAFETY: an open list of ours.
            unsafe { list.ResourceBarrier(&[barrier]) };
        };
        // SAFETY: the heap and all it shows live as long as the bench; each list runs to its end.
        unsafe {
            let (at, step) = (self.heap.GetGPUDescriptorHandleForHeapStart().ptr, u64::from(self.gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV)));
            let place = |n: usize| D3D12_GPU_DESCRIPTOR_HANDLE { ptr: at + n as u64 * step };
            let (size, depth_size) = (self.all[image].2, self.all[reads[0]].2);
            let tables = Views { depth: place(2 * reads[0]), rays: Some(place(2 * reads[1])), image: place(2 * image + 1), size, slices: 1, depth_size };
            self.gpu.run(|list| {
                list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
                turn(list, D3D12_RESOURCE_STATE_COMMON, D3D12_RESOURCE_STATE_UNORDERED_ACCESS);
                self.passes.record(list, false, &given, &tables, parts);
                turn(list, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COMMON);
            });
        }
    }

    /// So many frames of a view, as the engine's programs come: the light is found, then what is sent out is kept, then what is mirrored.
    fn frames(&self, view: &Camera, points: &[Point], count: usize, knows: bool) {
        self.put(DEPTH, |i| (NEAR / points[i].z).to_bits().into());
        self.put(NORMAL, |i| u64::from(oct24(points[i].facing)) | 0x4000_0000);
        self.put(SENT, |i| points[i].light.iter().enumerate().map(|(c, v)| u64::from(half(*v)) << (16 * c)).sum());
        let (camera, size) = (knows.then_some(*view), [W, H]);
        let given = Given { camera, ..Given::new([1.0, 0.0], size, PLAIN) };
        let gather = GATHERS;
        for _ in 0..count {
            self.run(FOUND, [DEPTH, NORMAL], given, &[gather[0], gather[1], gather[2], (Part::Raise, [W.div_ceil(8), H.div_ceil(8), 1])]);
            let keep = parts(Role::Keeps, &PLAIN, size, 1, false, false);
            self.run(SENT, [DEPTH, DEPTH], Given::new([1.0, 0.0], size, PLAIN), &keep);
        }
    }

    fn mirrors(&self, half: &[Point], knows: bool) {
        self.mirrors_as(half, knows, PLAIN, |_| false, |_| 0);
    }

    /// With what the player wants, which texels the title says are indoors, and the light that was there.
    fn mirrors_as(&self, half: &[Point], knows: bool, wanted: Wanted, room: impl Fn(usize) -> bool, was: impl Fn(usize) -> u64) {
        self.put(RAY, |i| (oct24(half[i].facing) | 0x8000_0000 | u32::from(room(i)) << 28).into());
        self.put(MIRRORED, was);
        let given = Given { wanted, rays: knows, ..Given::new([1.0, 0.0], [W, H], PLAIN) };
        self.run(MIRRORED, [DEPTH, RAY], given, &[(Part::Reflect, [W.div_ceil(16), H.div_ceil(16), 1])]);
    }
}

/// How the luminance of what was found goes with what is right: how much alike, how much of its contrast it has, and its mean over the right one.
fn alike(found: &[f32], right: &[f32]) -> [f32; 3] {
    let n = found.len() as f32;
    let mean = |v: &[f32]| v.iter().sum::<f32>() / n;
    let (a, b) = (mean(found), mean(right));
    let part = |v: &[f32], m: f32| (v.iter().map(|x| (x - m) * (x - m)).sum::<f32>() / n).sqrt();
    let both = found.iter().zip(right).map(|(x, y)| (x - a) * (y - b)).sum::<f32>() / n;
    [both / (part(found, a) * part(right, b)).max(1e-9), part(found, a) / a / (part(right, b) / b), a / b]
}

/// A floor mirrors the room there is, once the camera is known.
#[test]
fn what_is_mirrored_is_what_is_there() {
    let ahead = camera(EYE, 0.0);
    let points = picture(&ahead, [W, H]);
    let small = picture(&ahead, [W / 2, H / 2]);
    let ways: Vec<V3> = small.iter().map(|q| along(q.way, q.facing, -2.0 * dot(q.way, q.facing))).collect();
    let mirrored: Vec<V3> = small.iter().zip(&ways).map(|(q, w)| hit(along(q.p, q.n, 2e-3), *w).2).collect();
    // (What is mirrored into the surface itself is not looked at.)
    let shiny: Vec<usize> = (0..small.len()).filter(|&i| dot(ways[i], small[i].n) > 0.05).collect();
    let [without, with] = [false, true].map(|knows| {
        let bench = Bench::new()?;
        // The player looks around once, and then ahead.
        for heading in (0..12).map(|i| 30.0 * i as f32) {
            let view = camera(EYE, heading);
            bench.frames(&view, &picture(&view, [W, H]), 4, knows);
        }
        bench.frames(&ahead, &points, 12, knows);
        bench.mirrors(&small, knows);
        let shown = bench.got(MIRRORED);
        assert!(shown.iter().flatten().all(|v| v.is_finite()));
        assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
        let (a, b): (Vec<f32>, Vec<f32>) = shiny.iter().map(|&i| (luminance(shown[i]), luminance(mirrored[i]))).unzip();
        let of = alike(&a, &b);
        println!("what is mirrored, with the camera: {knows}: [alike, contrast, brightness] {of:.2?}");
        Some(of)
    });
    let (Some(without), Some(with)) = (without, with) else { return };
    assert!(with[0] > 0.6 && (0.7..1.5).contains(&with[1]) && (0.55..1.4).contains(&with[2]), "{with:.2?}");
    assert!(with[0] > without[0] + 0.3, "no better than without the camera");
}

/// Where a place is in a picture, if it is seen there: the texel, and what the picture has around it within `z`.
fn texel_of(view: &Camera, p: V3) -> Option<(usize, usize, f32)> {
    let [right, up, back] = view.axes();
    let to = along(p, view.eye(), -1.0);
    let z = -dot(to, back);
    let (x, y) = (dot(to, right) / (HALF[0] * z), dot(to, up) / (HALF[1] * z));
    (z > NEAR && x.abs() < 0.95 && y.abs() < 0.95).then(|| (((x * 0.5 + 0.5) * W as f32) as usize, ((0.5 - y * 0.5) * H as f32) as usize, z))
}

/// A direction by the engine's 13 bits a number, as the shader has it.
fn even_way(word: u32) -> V3 {
    let [x, y] = [word & 8191, word >> 13 & 8191].map(|v| v as f32 * (2.0 / 8191.0) - 1.0);
    let d = 1.0 - x.abs() - y.abs();
    let r = 1.0 - d.abs();
    let turn = if r > 0.0 { ((y.abs() - x.abs()) / r + 1.0) * std::f32::consts::FRAC_PI_4 } else { 0.0 };
    let flat = r * (2.0 - r * r).max(0.0).sqrt();
    [(turn.cos() * flat).copysign(x), (turn.sin() * flat).copysign(y), if d < 0.0 { r * r - 1.0 } else { 1.0 - r * r }]
}

const PROBES: [u32; 2] = [20, 11];
const RAYS_EACH: u32 = 128;
/// What the engine's program had for a ray: more than anything here sends out.
const SKY: u32 = 0x8804_0201 | 16 << 27;

impl Bench {
    /// The light of the rays of probes on the surfaces of a view, in the engine's buffers: for each ray where it begins, where it goes, and
    /// its word before and after. (One in seven is not in the list.)
    fn answers(&self, view: &Camera, points: &[Point]) -> Vec<(V3, V3, bool, u32)> {
        let texels: Vec<[u32; 2]> = (0..PROBES[0] * PROBES[1]).map(|i| [(i % PROBES[0]) * 16 + 7, (i / PROBES[0]) * 16 + 7]).collect();
        self.answers_at(view, points, &texels)
    }

    fn answers_at(&self, view: &Camera, points: &[Point], texels: &[[u32; 2]]) -> Vec<(V3, V3, bool, u32)> {
        let of = |t: &[u32; 2]| &points[(t[1] * W + t[0]) as usize];
        let count = texels.len() as u32 * RAYS_EACH;
        let ways: Vec<u32> = (0..count).map(|i| (i % RAYS_EACH).wrapping_mul(0x9e37_79b1) >> 6).collect();
        let listed: Vec<u32> = (0..count).filter(|i| i % RAYS_EACH % 7 != 3).map(|i| i / RAYS_EACH | (i % RAYS_EACH) << 16).collect();
        let probes: Vec<u32> = texels.iter().flat_map(|t| [t[0] | t[1] << 13, of(t).z.to_bits(), 0]).collect();
        // (The third list of four is the one: others have other numbers.)
        const LIST: u32 = 2;
        let begins = [9, 9, 5, 9];
        let list: Vec<u32> = std::iter::repeat_n(0, 5).chain(listed.iter().copied()).collect();
        let held = [vec![3 << 16, 1 << 16 | LIST], vec![0, 0, listed.len() as u32, 0], begins.to_vec(), list, ways.clone(), probes, vec![SKY; count as usize]].map(|words| {
            let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
            let buffer = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes.len() as u64, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
            self.gpu.write_buffer(&buffer, 0, &bytes);
            buffer
        });
        let given = Given { count: LIST, camera: Some(*view), ..Given::new([1.0, 0.0], [W, H], PLAIN) };
        // SAFETY: buffers of ours that live until the list is through.
        self.gpu.run(|list| unsafe { self.passes.answer(list, false, &given, std::array::from_fn(|i| held[i].GetGPUVirtualAddress()), count) });
        let after = self.gpu.read_buffer(&held[6], 0, u64::from(count) * 4);
        let after = after.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        (0..count).zip(after).map(|(i, word)| (along(of(&texels[(i / RAYS_EACH) as usize]).p, of(&texels[(i / RAYS_EACH) as usize]).n, 2e-3), even_way(ways[i as usize]), i % RAYS_EACH % 7 != 3, word)).collect()
    }
}

fn unpacked(v: u32) -> V3 {
    let by = ((v >> 27) as f32 - 24.0).exp2();
    [0, 9, 18].map(|at| (v >> at & 511) as f32 * by)
}

/// Somebody in red right before the eye, as the player is.
fn with_player(view: &Camera, mut points: Vec<Point>) -> Vec<Point> {
    let [_, _, back] = view.axes();
    let middle = along(along(view.eye(), back, -1.6), [0.0, 0.0, 1.0], -0.3);
    for q in &mut points {
        let to = along(view.eye(), middle, -1.0);
        let (b, c) = (dot(to, q.way), dot(to, to) - 0.35 * 0.35);
        let root = b * b - c;
        if root > 0.0 && -b - root.sqrt() < q.z {
            let t = -b - root.sqrt();
            let p = along(view.eye(), q.way, t);
            let n = unit(along(p, middle, -1.0));
            *q = Point { p, n, facing: n, way: q.way, light: [1.5, 0.02, 0.02], ball: true, z: -t * dot(q.way, back) };
        }
    }
    points
}

/// The rays of the engine's probes get the light of what is where they go, not of who stands before the eye; no other ray is touched.
#[test]
fn rays_of_probes_find_the_room() {
    let ahead = camera(EYE, 0.0);
    let points = picture(&ahead, [W, H]);
    for player in [false, true] {
        let Some(bench) = Bench::new() else { return };
        let seen = |view: &Camera| if player { with_player(view, picture(view, [W, H])) } else { picture(view, [W, H]) };
        let rays = bench.answers(&ahead, &points);
        assert!(rays.iter().all(|r| r.3 == SKY), "answered before anything was seen");
        for heading in (0..12).map(|i| 30.0 * i as f32) {
            let view = camera(EYE, heading);
            bench.frames(&view, &seen(&view), 4, true);
        }
        bench.frames(&ahead, &seen(&ahead), 12, true);
        let rays = bench.answers(&ahead, &points);
        assert!(rays.iter().all(|r| r.2 || r.3 == SKY), "a ray that is not in the list");
        let probes = by_probe(&rays);
        let (found, right): (Vec<f32>, Vec<f32>) = probes.iter().map(|(f, r)| (luminance(*f), luminance(*r))).unzip();
        let of = alike(&found, &right);
        let red = |of: fn(&(V3, V3)) -> V3| probes.iter().map(|p| of(p)[0]).sum::<f32>() / probes.iter().map(|p| of(p)[1]).sum::<f32>();
        let red = red(|p| p.0) / red(|p| p.1);
        println!("probes, somebody before the eye: {player}: [alike, contrast, brightness] {of:.2?}, red {red:.2}");
        assert!(of[0] > 0.6 && (0.5..1.5).contains(&of[1]) && (0.6..1.4).contains(&of[2]), "{of:.2?}");
        assert!((0.8..1.25).contains(&red), "everything is as red as who stands before the eye: {red:.2}");
        assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
    }
}

/// What each probe gets of its rays, as found and as right. (The engine has them all leave its surface.)
fn by_probe(rays: &[(V3, V3, bool, u32)]) -> Vec<(V3, V3)> {
    rays.chunks_exact(RAYS_EACH as usize)
        .map(|rays| {
            let of = rays.iter().filter(|r| r.2);
            let sums = of.fold(([0.0; 3], [0.0; 3]), |(found, right), r| (along(found, unpacked(r.3), 1.0), along(right, hit(r.0, r.1).2, 1.0)));
            (sums.0.map(|v| v / RAYS_EACH as f32), sums.1.map(|v| v / RAYS_EACH as f32))
        })
        .collect()
}

/// The camera goes up and looks down, as behind somebody who looks at the road: the floor is farther off then than what is remembered of it, and
/// no part of it may be dark for that.
#[test]
fn nothing_is_dark_when_the_camera_swings() {
    let Some(bench) = Bench::new() else { return };
    let low = [-0.6, 1.2, 0.3];
    for heading in (0..12).map(|i| 30.0 * i as f32).chain([0.0; 3]) {
        for down in [-50.0, 0.0, 50.0] {
            let view = looks(low, heading, down);
            bench.frames(&view, &picture(&view, [W, H]), 3, true);
        }
    }
    let high = looks([-0.6, 0.6, 1.9], 0.0, 50.0);
    let points = picture(&high, [W, H]);
    let dark = |frames: usize| {
        bench.frames(&high, &points, frames, true);
        let probes = by_probe(&bench.answers(&high, &points));
        let mut parts: Vec<f32> = probes.iter().map(|(found, right)| luminance(*found) / luminance(*right)).collect();
        parts.sort_by(f32::total_cmp);
        [parts[parts.len() / 20], parts[parts.len() / 2]]
    };
    let (soon, late) = (dark(2), dark(60));
    println!("probes after a swing: [darkest twentieth, middle] of what is right {soon:.2?}, later {late:.2?}");
    assert!([soon, late].iter().all(|v| v[0] > 0.6 && v[1] > 0.8), "the floor is dark: {soon:.2?}, later {late:.2?}");
    assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
}

/// The next room has its own light: rays there that go behind the wall between get none of what its near side sends out.
#[test]
fn a_wall_does_not_light_the_room_behind_it() {
    let Some(bench) = Bench::new() else { return };
    // (From where the far part of the room is seen past the end of the wall, which hides most of it. The wall's near side is a bright red.)
    let eye = [-1.6, 1.5, 1.6];
    let seen = |view: &Camera| {
        let mut points = picture(view, [W, H]);
        points.iter_mut().filter(|q| !q.ball && q.n[1] < -0.5 && (q.p[1] - WALL[0][1]).abs() < 1e-2).for_each(|q| q.light = [2.0, 0.0, 0.0]);
        points
    };
    for heading in (0..12).map(|i| 30.0 * i as f32).chain([-20.0; 4]) {
        let view = camera(eye, heading);
        bench.frames(&view, &seen(&view), 4, true);
    }
    let view = camera(eye, -20.0);
    let rays = bench.answers(&view, &picture(&view, [W, H]));
    // (Those from behind the wall that do not come out again on this side of it.)
    let behind: Vec<V3> = rays
        .iter()
        .filter(|r| r.2 && r.0[1] > WALL[1][1] + 0.05 && along(r.0, r.1, hit(r.0, r.1).0)[1] > WALL[1][1] - 1e-2)
        .map(|r| unpacked(r.3))
        .collect();
    let red = behind.iter().filter(|c| c[0] > 5.0 * c[1].max(0.02)).count() as f32 / behind.len() as f32;
    println!("probes behind a red wall: {} rays, {:.1} of a hundred red", behind.len(), 100.0 * red);
    assert!(behind.len() > 1000 && red < 0.03, "the wall's near side lights the room behind it: {red:.3}");
}

/// The light of what stands still is the same from wherever it is looked at: how much it wanders at places on the walls while somebody walks
/// through the room and turns, and how much it jumps from one frame to the next (both as parts of itself).
#[test]
fn light_stays_where_it_is_while_the_player_walks() {
    let Some(bench) = Bench::new() else { return };
    for heading in (0..12).map(|i| 30.0 * i as f32) {
        let view = camera(EYE, heading);
        bench.frames(&view, &picture(&view, [W, H]), 4, true);
    }
    // A walk of three metres that sways, some 1.5 metres a second at 30 frames a second.
    const FRAMES: usize = 60;
    let path = |i: usize| {
        let t = i as f32 / FRAMES as f32;
        camera([-0.3 - 1.6 * (t * 3.0).sin(), 3.0 * t, 1.6], 25.0 * (t * 6.0).sin() - 10.0)
    };
    let places: Vec<V3> = (0..4).flat_map(|k| picture(&path(k * FRAMES / 4), [32, 18])).filter(|q| !q.ball).map(|q| q.p).collect();
    let mut seen: Vec<Vec<(usize, f32)>> = vec![Vec::new(); places.len()];
    for i in 0..FRAMES {
        let view = path(i);
        let points = picture(&view, [W, H]);
        bench.frames(&view, &points, 1, true);
        // (A probe at each place that is seen now, always with the same rays.)
        let there = |p: &V3| texel_of(&view, *p).filter(|&(x, y, z)| (points[y * W as usize + x].z / z - 1.0).abs() < 0.02);
        let (which, texels): (Vec<usize>, Vec<[u32; 2]>) = places.iter().enumerate().filter_map(|(k, p)| there(p).map(|(x, y, _)| (k, [x as u32, y as u32]))).unzip();
        for (k, (found, _)) in which.into_iter().zip(by_probe(&bench.answers_at(&view, &points, &texels))) {
            seen[k].push((i, luminance(found).max(1e-4).ln()));
        }
    }
    seen.retain(|s| s.len() > 15);
    // What the whole picture does together is no smudge: the light of all places goes up and down with it.
    let mut whole = [(0.0, 0.0); FRAMES];
    for s in &mut seen {
        let mean = s.iter().map(|v| v.1).sum::<f32>() / s.len() as f32;
        for (i, v) in s {
            *v -= mean;
            whole[*i] = (whole[*i].0 + *v, whole[*i].1 + 1.0);
        }
    }
    let whole = whole.map(|(sum, n)| sum / f32::max(n, 1.0));
    let drift = (whole.iter().map(|v| v * v).sum::<f32>() / FRAMES as f32).sqrt();
    let (mut wander, mut jumps) = (Vec::new(), Vec::new());
    for s in &mut seen {
        s.iter_mut().for_each(|(i, v)| *v -= whole[*i]);
        let mean = s.iter().map(|v| v.1).sum::<f32>() / s.len() as f32;
        wander.push((s.iter().map(|v| (v.1 - mean).powi(2)).sum::<f32>() / s.len() as f32).sqrt());
        jumps.extend(s.windows(2).filter(|w| w[1].0 == w[0].0 + 1).map(|w| (w[1].1 - w[0].1).abs()));
    }
    let of = |v: &mut Vec<f32>| {
        v.sort_by(f32::total_cmp);
        [v.iter().sum::<f32>() / v.len() as f32, v[v.len() * 95 / 100]]
    };
    let (places, wander, jumps) = (wander.len(), of(&mut wander), of(&mut jumps));
    println!("{places} places: [mean, worst twentieth] wander {wander:.3?}, jump {jumps:.4?}, all together {drift:.3}");
    assert!(places > 200 && wander[0] < 0.065 && jumps[0] < 0.03, "dark patches go along with the player");
    assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
}

/// The reflection estimate is for the surfaces the title says are indoors, or for the others, as the player has it; the light on the rest stays
/// as the title left it.
#[test]
fn reflections_go_by_what_is_indoors() {
    let Some(bench) = Bench::new() else { return };
    let ahead = camera(EYE, 0.0);
    bench.frames(&ahead, &picture(&ahead, [W, H]), 12, true);
    let small = picture(&ahead, [W / 2, H / 2]);
    // (The left half is a room, away from the line between the two.)
    let room = |i: usize| (i as u32 % (W / 2)) < W / 4;
    let clear = |i: usize| (i as u32 % (W / 2)).abs_diff(W / 4) > 8;
    const WAS: V3 = [6.0, 7.0, 9.0];
    let sky: u64 = WAS.iter().enumerate().map(|(c, v)| u64::from(half(*v)) << (16 * c)).sum();
    for (indoors, outdoors) in [(true, false), (false, true), (true, true), (false, false)] {
        bench.mirrors_as(&small, true, Wanted { indoors, outdoors, own_colour: 1.0, ..PLAIN }, room, |_| sky);
        for (i, now) in bench.got(MIRRORED).into_iter().enumerate().filter(|(i, _)| clear(*i)) {
            if if room(i) { indoors } else { outdoors } {
                assert!(luminance(now) < 0.5 * luminance(WAS), "the sky is in a room's reflections still: {now:?}");
            } else {
                assert!((0..3).all(|c| (now[c] - WAS[c]).abs() < 0.02), "{now:?} is not as it was");
            }
        }
    }
    assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
}

/// Of the sky in glass outdoors only the share chosen stays, with either pass; rooms and what the screen showed keep all theirs.
#[test]
fn glass_outdoors_keeps_its_share_of_the_sky() {
    let Some(bench) = Bench::new() else { return };
    let ahead = camera(EYE, 0.0);
    bench.frames(&ahead, &picture(&ahead, [W, H]), 12, true);
    let small = picture(&ahead, [W / 2, H / 2]);
    let room = |i: usize| (i as u32 % (W / 2)) < W / 4;
    let clear = |i: usize| (i as u32 % (W / 2)).abs_diff(W / 4) > 8;
    let on_screen = |i: usize| (i as u32 / (W / 2)) < H / 8;
    const WAS: V3 = [6.0, 7.0, 9.0];
    let sky: u64 = WAS.iter().enumerate().map(|(c, v)| u64::from(half(*v)) << (16 * c)).sum();
    for part in [Part::Reflect, Part::Bound] {
        for glass_sky in [1.0, 0.4, 0.0] {
            let wanted = Wanted { outdoors: false, own_colour: 1.0, glass_sky, ..PLAIN };
            bench.put(RAY, |i| {
                (oct24(small[i].facing) | if on_screen(i) { 0x4000_0000 } else { 0x8000_0000 } | u32::from(room(i)) << 28).into()
            });
            bench.put(MIRRORED, |_| sky);
            let given = Given { wanted, rays: true, ..Given::new([1.0, 0.0], [W, H], PLAIN) };
            bench.run(MIRRORED, [DEPTH, RAY], given, &[(part, [W.div_ceil(16), H.div_ceil(16), 1])]);
            for (i, now) in bench.got(MIRRORED).into_iter().enumerate().filter(|(i, _)| clear(*i)) {
                let stays = if on_screen(i) { 1.0 } else { glass_sky };
                if on_screen(i) || !room(i) {
                    assert!((0..3).all(|c| (now[c] - WAS[c] * stays).abs() < 0.03), "{part:?} at {glass_sky}: {now:?}");
                } else {
                    assert!(luminance(now) < 0.5 * luminance(WAS), "{part:?}: the sky is in a room's glass still: {now:?}");
                }
            }
        }
    }
    assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
}

/// Smoke in a room is no brighter than so many times the light there, whatever the sky sends into it, and its colour stays; what is darker is not
/// touched.
#[test]
fn smoke_is_no_brighter_than_the_room() {
    let Some(bench) = Bench::new() else { return };
    let ahead = camera(EYE, 0.0);
    bench.frames(&ahead, &picture(&ahead, [W, H]), 12, true);
    let mean = {
        let bytes = bench.gpu.read_buffer(&bench.passes.cells, CELLS * 16, 16);
        let of = |i: usize| f32::from_le_bytes(bytes[4 * i..4 * i + 4].try_into().unwrap());
        luminance([of(0), of(1), of(2)])
    };
    const D: u32 = 16;
    let [w, h] = [W / 8, H / 8];
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE3D,
        Width: w.into(),
        Height: h,
        DepthOrArraySize: D as u16,
        MipLevels: 1,
        Format: DXGI_FORMAT_R11G11B10_FLOAT,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    assert!(image_fits(Role::Transparent, &desc) && !image_fits(Role::Misses, &desc));
    let device = &bench.gpu.device;
    // SAFETY: plain creations on our own device; the list runs to its end before anything of it goes.
    unsafe {
        let mut volume: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_UNORDERED_ACCESS, None, &mut volume).unwrap();
        let volume = volume.unwrap();
        let heap_of = |flags| -> ID3D12DescriptorHeap {
            device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 2, Flags: flags, NodeMask: 0 }).unwrap()
        };
        let (shown, plain) = (heap_of(D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE), heap_of(D3D12_DESCRIPTOR_HEAP_FLAG_NONE));
        for heap in [&shown, &plain] {
            device.CreateUnorderedAccessView(&volume, None, None, heap.GetCPUDescriptorHandleForHeapStart());
        }
        let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV);
        let null = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: DXGI_FORMAT_R32_FLOAT,
            ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
        };
        let mut second = shown.GetCPUDescriptorHandleForHeapStart();
        second.ptr += step as usize;
        device.CreateShaderResourceView(None, Some(&null), second);
        let image = shown.GetGPUDescriptorHandleForHeapStart();
        let depth = D3D12_GPU_DESCRIPTOR_HANDLE { ptr: image.ptr + u64::from(step) };
        let views = Views { depth, rays: None, image, size: [w, h], slices: D, depth_size: [w, h] };
        for (sent, most) in [([20.0f32, 24.0, 30.0], 5.0f32), ([20.0, 24.0, 30.0], 1.0), ([1e-3, 2e-3, 1e-3], 5.0)] {
            for dark_rooms in [false, true] {
                let wanted = Wanted { smoke: most, dark_rooms, ..PLAIN };
                let pitch = (w * 4).next_multiple_of(256);
                let rows = committed(device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * h * D), D3D12_RESOURCE_FLAG_NONE);
                bench.gpu.run(|list| {
                    list.SetDescriptorHeaps(&[Some(shown.clone())]);
                    list.ClearUnorderedAccessViewFloat(image, plain.GetCPUDescriptorHandleForHeapStart(), &volume, &[sent[0], sent[1], sent[2], 0.0], &[]);
                    bench.passes.record(list, false, &Given::new([1.0, most], [w, h], wanted), &views, &parts(Role::Transparent, &wanted, [w, h], D, true, true));
                    let turn = |from, to| D3D12_RESOURCE_BARRIER {
                        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
                        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
                        Anonymous: D3D12_RESOURCE_BARRIER_0 {
                            Transition: std::mem::ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                                pResource: std::mem::transmute_copy(&volume),
                                Subresource: 0,
                                StateBefore: from,
                                StateAfter: to,
                            }),
                        },
                    };
                    list.ResourceBarrier(&[turn(D3D12_RESOURCE_STATE_UNORDERED_ACCESS, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    let place = |r: &ID3D12Resource, kind, what| D3D12_TEXTURE_COPY_LOCATION { pResource: std::mem::transmute_copy(r), Type: kind, Anonymous: what };
                    let from = place(&volume, D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX, D3D12_TEXTURE_COPY_LOCATION_0 { SubresourceIndex: 0 });
                    let footprint = D3D12_SUBRESOURCE_FOOTPRINT { Format: DXGI_FORMAT_R11G11B10_FLOAT, Width: w, Height: h, Depth: D, RowPitch: pitch };
                    let to = D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: footprint } };
                    list.CopyTextureRegion(&place(&rows, D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT, to), 0, 0, 0, &from, None);
                    list.ResourceBarrier(&[turn(D3D12_RESOURCE_STATE_COPY_SOURCE, D3D12_RESOURCE_STATE_UNORDERED_ACCESS)]);
                });
                let bytes = bench.gpu.read_buffer(&rows, 0, u64::from(pitch * h * D));
                let small = |v: u32, bits: u32| -> f32 {
                    let (e, m) = (v >> bits, v & ((1 << bits) - 1));
                    let part = m as f32 / (1 << bits) as f32;
                    if e == 0 { part * (-14f32).exp2() } else { (1.0 + part) * (e as f32 - 15.0).exp2() }
                };
                let texel = |x: u32, y: u32, z: u32| {
                    let at = ((z * h + y) * pitch + 4 * x) as usize;
                    let v = u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());
                    [small(v & 0x7ff, 6), small(v >> 11 & 0x7ff, 6), small(v >> 22, 5)]
                };
                // At the eye it is held by the room's mean alone (or by less, in a dark room's corner).
                for (x, y) in [(3, 3), (w / 2, h / 2), (w - 4, h - 4)] {
                    let (now, far) = (texel(x, y, 0), texel(x, y, D - 1));
                    let has = luminance(sent).min(most * mean);
                    assert!(luminance(now) < 1.1 * has && (dark_rooms || luminance(now) > 0.9 * has), "{now:?} for {has}, {dark_rooms}");
                    assert!(luminance(far) <= luminance(sent) * 1.05 && luminance(far) > 0.0, "{far:?}");
                    assert!((now[2] / now[0] - sent[2] / sent[0]).abs() < 0.12, "the colour of {now:?}");
                }
            }
        }
    }
    assert!(bench.gpu.complaints().is_empty(), "{:?}", bench.gpu.complaints());
}

/// The depth kept for the reflections is the one there was, texel for texel, and passes read it
/// right behind the one that kept it, without a layout of its own.
#[test]
fn the_depth_is_kept_as_it_was() {
    let Some(gpu) = Gpu::get() else { return };
    let passes = Passes::new(&gpu.device, |bytes| Some(committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS))).unwrap();
    let (device, size) = (&gpu.device, [93u32, 53u32]);
    let first = kept_depth_on(device, size).unwrap();
    let kept = [kept_depth_on(device, size).unwrap(), kept_depth_on(device, size).unwrap()];
    let pitch = (size[0] * 4).next_multiple_of(256);
    let bytes = pitch * size[1];
    let mut rows = vec![0u8; bytes as usize];
    for (i, at) in (0..size[1]).flat_map(|y| (0..size[0]).map(move |x| (y * pitch + 4 * x) as usize)).enumerate() {
        rows[at..at + 4].copy_from_slice(&(i as f32 / 5000.0).to_le_bytes());
    }
    let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, bytes.into(), D3D12_RESOURCE_FLAG_NONE);
    gpu.write_buffer(&buffer, 0, &rows);
    gpu.copy_rows(&first, &buffer, DXGI_FORMAT_R32_FLOAT, size, pitch, true);
    // SAFETY: as in the bench.
    unsafe {
        let heap: ID3D12DescriptorHeap = device
            .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 4, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 })
            .unwrap();
        let step = u64::from(device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV));
        let (cpu, card) = (heap.GetCPUDescriptorHandleForHeapStart().ptr, heap.GetGPUDescriptorHandleForHeapStart().ptr);
        let slot = |i: u64| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu + (i * step) as usize };
        device.CreateShaderResourceView(&first, None, slot(0));
        device.CreateUnorderedAccessView(&kept[0], None, None, slot(1));
        device.CreateShaderResourceView(&kept[0], None, slot(2));
        device.CreateUnorderedAccessView(&kept[1], None, None, slot(3));
        let views = |i: u64| Views {
            depth: D3D12_GPU_DESCRIPTOR_HANDLE { ptr: card + i * step },
            rays: None,
            image: D3D12_GPU_DESCRIPTOR_HANDLE { ptr: card + (i + 1) * step },
            size,
            slices: 1,
            depth_size: size,
        };
        let given = Given::new([0.0; 2], size, PLAIN);
        gpu.run(|list| {
            list.SetDescriptorHeaps(&[Some(heap.clone())]);
            for i in [0, 2] {
                passes.record(list, false, &given, &views(i), &[(Part::KeepDepth, [size[0].div_ceil(8), size[1].div_ceil(8), 1])]);
            }
        });
    }
    for texture in &kept {
        let back = committed(device, D3D12_HEAP_TYPE_DEFAULT, bytes.into(), D3D12_RESOURCE_FLAG_NONE);
        gpu.copy_rows(texture, &back, DXGI_FORMAT_R32_FLOAT, size, pitch, false);
        let got = gpu.read_buffer(&back, 0, bytes.into());
        for y in 0..size[1] {
            let at = (y * pitch) as usize..(y * pitch + 4 * size[0]) as usize;
            assert_eq!(got[at.clone()], rows[at], "row {y}");
        }
    }
    assert_eq!(gpu.complaints(), Vec::<String>::new());
}

/// What each pass takes on this card, at the sizes the title has them. `cargo test -p larp-gpu --release estimate -- --ignored --nocapture`
#[test]
#[ignore = "prints the passes' times on this card"]
fn what_the_passes_take() {
    let Some(gpu) = Gpu::get() else { return };
    let passes = Passes::new(&gpu.device, |bytes| Some(committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS))).unwrap();
    let device = &gpu.device;
    for [w, h] in [[960u32, 540u32], [1280, 720]] {
        let view = camera(EYE, 0.0);
        // SAFETY: as in the bench.
        unsafe {
            let heap: ID3D12DescriptorHeap = device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC { Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, NumDescriptors: 8, Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE, NodeMask: 0 })
                .unwrap();
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let mut slot = 0;
            let mut texture = |format, [w, h]: [u32; 2]| {
                let desc = D3D12_RESOURCE_DESC {
                    Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D, Width: w.into(), Height: h, DepthOrArraySize: 1, MipLevels: 1, Format: format,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS, ..Default::default()
                };
                let (mut made, kind) = (None::<ID3D12Resource>, D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() });
                device.CreateCommittedResource(&kind, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made).unwrap();
                let made = made.unwrap();
                let at = heap.GetCPUDescriptorHandleForHeapStart().ptr + slot * step;
                device.CreateShaderResourceView(&made, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at });
                device.CreateUnorderedAccessView(&made, None, None, D3D12_CPU_DESCRIPTOR_HANDLE { ptr: at + step });
                let first = heap.GetGPUDescriptorHandleForHeapStart().ptr + (slot * step) as u64;
                slot += 2;
                (made, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: first }, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: first + step as u64 })
            };
            let put = |to: &ID3D12Resource, [w, h]: [u32; 2], texel: &dyn Fn(usize) -> u32| {
                let pitch = (w * 4).next_multiple_of(256);
                let mut rows = vec![0u8; (pitch * h) as usize];
                for (i, at) in (0..h).flat_map(|y| (0..w).map(move |x| (y * pitch + 4 * x) as usize)).enumerate() {
                    rows[at..at + 4].copy_from_slice(&texel(i).to_le_bytes());
                }
                let buffer = committed(device, D3D12_HEAP_TYPE_DEFAULT, rows.len() as u64, D3D12_RESOURCE_FLAG_NONE);
                gpu.write_buffer(&buffer, 0, &rows);
                gpu.copy_rows(to, &buffer, to.GetDesc().Format, [w, h], pitch, true);
            };
            let half = [w / 2, h / 2];
            let (depth, depth_read, _) = texture(DXGI_FORMAT_R32_FLOAT, [w, h]);
            let (_light, _, light_write) = texture(DXGI_FORMAT_R32_UINT, [w, h]);
            let (sent, _, sent_write) = texture(DXGI_FORMAT_R11G11B10_FLOAT, half);
            let (rays, rays_read, _) = texture(DXGI_FORMAT_R32_UINT, half);
            let points = picture(&view, [w, h]);
            let small = picture(&view, half);
            put(&depth, [w, h], &|i| (NEAR / points[i].z).to_bits());
            put(&sent, half, &|_| 0x3c0 | 0x3c0 << 11 | 0x1e0 << 22);
            put(&rays, half, &|i| oct24(small[i].facing) | 0x9000_0000);
            let stamps: ID3D12QueryHeap = {
                let mut q = None;
                device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2, NodeMask: 0 }, &mut q).unwrap();
                q.unwrap()
            };
            let ticks = gpu.queue.GetTimestampFrequency().unwrap() as f64;
            let wanted = Wanted { outdoors: false, own_colour: 1.0, ..PLAIN };
            let given = Given { camera: Some(view), ..Given::new([1.0, 1.0], [w, h], wanted) };
            let views = |image, size, rays| Views { depth: depth_read, rays, image, size, slices: 1, depth_size: [w, h] };
            for (name, given, views, parts) in [
                ("keep, mean, remember, surround", Given { camera: None, ..given }, views(sent_write, half, None), parts(Role::Keeps, &wanted, half, 1, true, false)),
                ("view, place, gather, gather_more", given, views(light_write, [w, h], None), parts(Role::Resolves, &wanted, [w, h], 1, true, false)),
                ("the same and raise", given, views(light_write, [w, h], None), parts(Role::Resolves, &wanted, [w, h], 1, false, false)),
                ("reflect_light", Given { rays: true, ..given }, views(sent_write, half, Some(rays_read)), parts(Role::Misses, &wanted, half, 1, true, true)),
                ("bound_light", Given { rays: true, camera: None, ..given }, views(sent_write, half, Some(rays_read)), vec![(Part::Bound, [half[0].div_ceil(8), half[1].div_ceil(8), 1])]),
            ] {
                let mut best = f64::MAX;
                for _ in 0..12 {
                    let back = committed(device, D3D12_HEAP_TYPE_DEFAULT, 16, D3D12_RESOURCE_FLAG_NONE);
                    gpu.run(|list| {
                        list.SetDescriptorHeaps(&[Some(heap.clone())]);
                        list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0);
                        passes.record(list, false, &given, &views, &parts);
                        list.EndQuery(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 1);
                        list.ResolveQueryData(&stamps, D3D12_QUERY_TYPE_TIMESTAMP, 0, 2, &back, 0);
                    });
                    let b = gpu.read_buffer(&back, 0, 16);
                    let [from, to] = [0, 8].map(|at| u64::from_le_bytes(b[at..at + 8].try_into().unwrap()));
                    best = best.min((to - from) as f64 / ticks * 1e3);
                }
                println!("{w}x{h}: {name}: {best:.3} ms");
            }
        }
    }
}
