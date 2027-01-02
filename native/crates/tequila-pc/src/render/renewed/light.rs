//! What the frames before leave of the light from other surfaces, on the card and on WARP: a wall lit by made-up grain, frame after frame. Every frame
//! writes the history the next one reads, as in the game.
use std::mem::ManuallyDrop;

use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use super::super::testgpu::{Gpu, committed};
use super::LIGHT;

const SIZE: [u32; 2] = [256, 32];
/// How far the view reaches to a side, as a share of the depth: a piece of a picture, so a pixel is about as wide an angle as in the game.
const REACH: [f32; 2] = [0.1; 2];
/// How far off the wall is.
const FAR: f32 = 10.0;
/// A probe's light reaches this far.
const PATCH: u32 = 8;
/// The pictures it reads (`t0..`) and writes (`u0..`), and which of them have whole numbers.
const READS: usize = 20;
const WRITES: usize = 11;
const WHOLE_READS: [usize; 7] = [1, 3, 5, 9, 12, 18, 19];
const WHOLE_WRITES: [usize; 2] = [1, 10];
/// What a frame reads of what the one before it wrote: (`t`, `u`).
const HISTORY: [(usize, usize); 6] = [(7, 0), (8, 2), (9, 1), (10, 6), (15, 9), (17, 5)];
const HALF: (usize, usize) = (19, 10);
/// The matte, the glossy and the translucent light, as written.
const LIGHTS: [usize; 3] = [6, 9, 5];

type Texel = [u32; 4];

fn f(v: [f32; 4]) -> Texel {
    v.map(f32::to_bits)
}

/// Light of the frame `n`: patches as large as [`PATCH`], each brighter or darker by itself in every frame, about `level`.
fn grain(size: [u32; 2], n: u32, level: f32) -> Vec<Texel> {
    lit(size, |x, y| level * grain_at(n, x, y))
}

fn lit(size: [u32; 2], at: impl Fn(u32, u32) -> f32) -> Vec<Texel> {
    (0..size[1]).flat_map(|y| (0..size[0]).map(|x| f([at(x, y); 4])).collect::<Vec<_>>()).collect()
}

fn grain_at(n: u32, x: u32, y: u32) -> f32 {
    let mut h = (x / PATCH).wrapping_mul(0x9e37_79b1) ^ (y / PATCH).wrapping_mul(0x85eb_ca77) ^ n.wrapping_mul(0xc2b2_ae3d);
    for _ in 0..3 {
        h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
    }
    0.6 + 0.8 * (h >> 8) as f32 / 16_777_216.0
}

/// A run of the program: a flat wall, matte, glossy and letting light through at once, that the view moves over by `step` pixels a frame.
struct Wall<'a> {
    gpu: &'a Gpu,
    size: [u32; 2],
    signature: ID3D12RootSignature,
    pipeline: ID3D12PipelineState,
    heap: ID3D12DescriptorHeap,
    stride: usize,
    buffers: Vec<ID3D12Resource>,
    read: Vec<ID3D12Resource>,
    /// Two of each, in turn the frame's own and the last one's.
    written: [Vec<ID3D12Resource>; 2],
    groups: u32,
    frame: u32,
}

fn texture(gpu: &Gpu, size: [u32; 2], whole: bool) -> ID3D12Resource {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: format(whole),
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
        ..Default::default()
    };
    let at_home = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
    let mut made: Option<ID3D12Resource> = None;
    // SAFETY: a plain creation.
    unsafe { gpu.device.CreateCommittedResource(&at_home, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
    made.unwrap()
}

fn format(whole: bool) -> DXGI_FORMAT {
    if whole { DXGI_FORMAT_R32G32B32A32_UINT } else { DXGI_FORMAT_R32G32B32A32_FLOAT }
}

fn buffer(gpu: &Gpu, words: &[u32]) -> ID3D12Resource {
    // (A view of constants is whole blocks of 256 bytes.)
    let made =
        committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, (words.len() as u64 * 4).next_multiple_of(256), D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS);
    gpu.write_buffer(&made, 0, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());
    made
}

fn held(gpu: &Gpu, texels: &[Texel]) -> ID3D12Resource {
    buffer(gpu, &texels.iter().flatten().copied().collect::<Vec<u32>>())
}

fn fill(gpu: &Gpu, size: [u32; 2], to: &ID3D12Resource, whole: bool, texels: &[Texel]) {
    gpu.copy_rows(to, &held(gpu, texels), format(whole), size, size[0] * 16, true);
}

fn root(gpu: &Gpu) -> ID3D12RootSignature {
    let ranges = [(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, READS, 0), (D3D12_DESCRIPTOR_RANGE_TYPE_UAV, WRITES, READS)].map(|(kind, count, at)| {
        D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count as u32,
            BaseShaderRegister: 0,
            RegisterSpace: 2,
            OffsetInDescriptorsFromTableStart: at as u32,
        }
    });
    let all = |kind, what| D3D12_ROOT_PARAMETER { ParameterType: kind, Anonymous: what, ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL };
    let mut parameters = vec![all(
        D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
        D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 8 } },
    )];
    for (kind, count) in [(D3D12_ROOT_PARAMETER_TYPE_CBV, 4), (D3D12_ROOT_PARAMETER_TYPE_SRV, 3)] {
        parameters.extend(
            (128..128 + count)
                .map(|at| all(kind, D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: at, RegisterSpace: 1 } })),
        );
    }
    let table = D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() };
    parameters.push(all(D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE, D3D12_ROOT_PARAMETER_0 { DescriptorTable: table }));
    let samplers = [0, 1].map(|at| D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        ShaderRegister: at,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..Default::default()
    });
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: parameters.len() as u32,
        pParameters: parameters.as_ptr(),
        NumStaticSamplers: 2,
        pStaticSamplers: samplers.as_ptr(),
        ..Default::default()
    };
    let mut blob = None;
    // SAFETY: what the description points at outlives both calls.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
        let blob = blob.unwrap();
        gpu.device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), blob.GetBufferSize())).unwrap()
    }
}

impl<'a> Wall<'a> {
    /// `group`: rows of a group of the program.
    fn new(gpu: &'a Gpu, code: &[u8], group: u32, step: f32) -> Wall<'a> {
        // (A point `step` pixels further right in the frame before, whatever its depth.)
        Self::seen_from(gpu, code, group, SIZE, REACH, [2.0 * step / SIZE[0] as f32, 0.0], step)
    }

    /// `before`: how much further right a point was in the frame before, of the picture's half: whatever its depth, and over its depth. `step`: how
    /// many pixels that is for the wall.
    fn seen_from(gpu: &'a Gpu, code: &[u8], group: u32, size: [u32; 2], reach: [f32; 2], turned: [f32; 2], step: f32) -> Wall<'a> {
        let [w, h] = size.map(|v| v as f32);
        let pixels = (size[0] * size[1]) as usize;
        let one = 1.0f32;
        let mut main = [[0f32; 4]; 33];
        main[1] = [w, h, 1.0 / w, 1.0 / h];
        main[2] = [f32::from_bits(1), 0.0, 0.0, 0.0];
        main[7][3] = 10.0;
        main[8] = [0.0, f32::from_bits(15), f32::from_bits(15), 1.0];
        main[16] = [0.0, 0.0, 10.0, 0.0];
        [main[21], main[22], main[23]] = [[reach[0], 0.0, 0.0, 0.0], [0.0, reach[1], 0.0, 0.0], [0.0, 0.0, one, 0.0]];
        main[30][2] = 1.0;
        let mut before = [[0f32; 4]; 30];
        [before[26], before[27], before[28]] = [[1.0 / reach[0], 0.0, 0.0, 0.0], [0.0, 1.0 / reach[1], 0.0, 0.0], [turned[0], 0.0, 0.0, one]];
        before[29][0] = turned[1];
        let mut tones = [[0f32; 4]; 43];
        tones[9][0] = 0.1;
        let tiles = [[0f32; 4]; 158];
        // The view's words from its byte 8 on: the depth's two, then the ray through a pixel; a cleared depth at 56, the motion's scale at 76.
        let mut view = [0f32; 24];
        [view[2], view[4], view[8], view[12]] = [FAR / 2.0, reach[0], reach[1], one];
        [view[14], view[19], view[20]] = [1000.0, one, one];
        let blocks = |rows: &[[f32; 4]]| buffer(gpu, &rows.iter().flatten().map(|v| v.to_bits()).collect::<Vec<_>>());
        let words = |all: &[f32]| buffer(gpu, &all.iter().map(|v| v.to_bits()).collect::<Vec<_>>());
        let buffers = vec![blocks(&main), blocks(&tiles), blocks(&before), blocks(&tones), words(&view), words(&[one, one]), words(&[one])];

        let read: Vec<_> = (0..READS).map(|i| texture(gpu, size, WHOLE_READS.contains(&i))).collect();
        let written = [(); 2].map(|()| (0..WRITES).map(|i| texture(gpu, size, WHOLE_WRITES.contains(&i))).collect::<Vec<_>>());
        for (i, t) in read.iter().enumerate() {
            let texel = match i {
                0 => f([0.5; 4]),
                // Facing the viewer, twelve bits a direction.
                2 => f([0.0, 136.0 / 255.0, 128.0 / 255.0, 0.0]),
                // Somewhat smooth: the title keeps two frames of such a surface.
                3 => [0x02; 4],
                6 => f([step / w, 0.0, 0.0, 0.0]),
                12 => [12; 4],
                13 => f([one; 4]),
                _ => [0; 4],
            };
            fill(gpu, size, t, WHOLE_READS.contains(&i), &vec![texel; pixels]);
        }
        for (i, t) in written.iter().flat_map(|w| w.iter().enumerate()) {
            fill(gpu, size, t, WHOLE_WRITES.contains(&i), &vec![[0; 4]; pixels]);
        }

        let signature = root(gpu);
        // SAFETY: plain creations; the description outlives the calls.
        unsafe {
            let mut desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                pRootSignature: ManuallyDrop::new(Some(signature.clone())),
                CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                ..Default::default()
            };
            let pipeline: ID3D12PipelineState = gpu.device.CreateComputePipelineState(&desc).unwrap();
            ManuallyDrop::drop(&mut desc.pRootSignature);
            let desc = D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: 2 * (READS + WRITES) as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            };
            let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&desc).unwrap();
            let stride = gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let place = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * stride };
            for turn in 0..2 {
                for i in 0..READS {
                    let last = HISTORY.iter().chain([&HALF]).find(|(t, _)| *t == i).map(|&(_, u)| &written[1 - turn][u]);
                    gpu.device.CreateShaderResourceView(last.unwrap_or(&read[i]), None, place(turn * (READS + WRITES) + i));
                }
                for i in 0..WRITES {
                    gpu.device.CreateUnorderedAccessView(&written[turn][i], None, None, place(turn * (READS + WRITES) + READS + i));
                }
            }
            Wall { gpu, size, signature, pipeline, heap, stride, buffers, read, written, groups: size[1] / group, frame: 0 }
        }
    }

    /// One frame lit by `light`: what is written of the three lights.
    fn draw(&mut self, light: &[Texel]) -> [Vec<f32>; 3] {
        for i in [4, 14, 16] {
            fill(self.gpu, self.size, &self.read[i], false, light);
        }
        // (The engine counts its frames to 32.)
        self.gpu.write_buffer(&self.buffers[0], 0x28, &(self.frame % 32).to_le_bytes());
        self.frame += 1;
        self.again(1);
        LIGHTS.map(|i| self.seen(i))
    }

    /// One frame of matte light alone, without a look at it.
    fn go_on(&mut self, light: &ID3D12Resource) {
        self.gpu.copy_rows(&self.read[4], light, format(false), self.size, self.size[0] * 16, true);
        self.frame += 1;
        self.again(1);
    }

    /// The last frame `times` over, from the same history.
    fn again(&self, times: u32) {
        let turn = ((self.frame - 1) % 2) as usize;
        let user = [0u32; 8];
        // SAFETY: a list that runs to its end before what it uses goes.
        self.gpu.run(|l| unsafe {
            l.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            l.SetComputeRootSignature(&self.signature);
            l.SetPipelineState(&self.pipeline);
            l.SetComputeRoot32BitConstants(0, 8, user.as_ptr().cast(), 0);
            for (i, b) in self.buffers.iter().enumerate() {
                let at = b.GetGPUVirtualAddress();
                if i < 4 { l.SetComputeRootConstantBufferView(1 + i as u32, at) } else { l.SetComputeRootShaderResourceView(1 + i as u32, at) }
            }
            let table = self.heap.GetGPUDescriptorHandleForHeapStart().ptr + (turn * (READS + WRITES) * self.stride) as u64;
            l.SetComputeRootDescriptorTable(8, D3D12_GPU_DESCRIPTOR_HANDLE { ptr: table });
            (0..times).for_each(|_| l.Dispatch(self.size[0] / 8, self.groups, 1));
        });
    }

    /// The red of a picture's pixels.
    fn seen(&self, output: usize) -> Vec<f32> {
        let picture = &self.written[((self.frame - 1) % 2) as usize][output];
        let bytes = u64::from(self.size[0] * self.size[1]) * 16;
        let to = committed(&self.gpu.device, D3D12_HEAP_TYPE_DEFAULT, bytes, D3D12_RESOURCE_FLAG_NONE);
        self.gpu.copy_rows(picture, &to, format(WHOLE_WRITES.contains(&output)), self.size, self.size[0] * 16, false);
        let bytes = self.gpu.read_buffer(&to, 0, bytes);
        bytes.as_chunks::<16>().0.iter().map(|t| f32::from_le_bytes([t[0], t[1], t[2], t[3]])).collect()
    }
}

/// The pixels away from the edges, and so far from where a moving view uncovers something that their history is whole.
fn inner(all: &[f32]) -> impl Iterator<Item = f32> + '_ {
    let [w, h] = SIZE.map(|v| v as usize);
    (4..h - 4).flat_map(move |y| (4..w - 120).map(move |x| all[y * w + x]))
}

fn mean(all: &[f32]) -> f32 {
    inner(all).sum::<f32>() / inner(all).count() as f32
}

/// By how much a pixel changes from frame to frame, as a share of the light, once the history is whole: for each of the three lights; and their levels.
fn unrest(gpu: &Gpu, code: &[u8], group: u32, step: f32) -> [[f32; 2]; 3] {
    let mut wall = Wall::new(gpu, code, group, step);
    let mut last = wall.draw(&grain(SIZE, 0, 1.0));
    let mut all = [[0.0; 2]; 3];
    const FROM: u32 = 40;
    const TO: u32 = 80;
    for n in 1..TO {
        let now = wall.draw(&grain(SIZE, n, 1.0));
        if n >= FROM {
            for ((all, now), last) in all.iter_mut().zip(&now).zip(&last) {
                all[0] += inner(now).zip(inner(last)).map(|(a, b)| (a - b).abs()).sum::<f32>() / inner(now).count() as f32 / (TO - FROM) as f32;
                all[1] += mean(now) / (TO - FROM) as f32;
            }
        }
        last = now;
    }
    all.map(|[change, level]| [change / level, level])
}

fn ours() -> &'static [u8] {
    super::RENEWED.iter().find(|r| r.0 == LIGHT).unwrap().1[0]
}

/// The card, if its waves can be 32 wide.
fn card() -> Option<Gpu> {
    let gpu = Gpu::get()?;
    let mut waves = D3D12_FEATURE_DATA_D3D12_OPTIONS1::default();
    // SAFETY: a plain query.
    unsafe { gpu.device.CheckFeatureSupport(D3D12_FEATURE_D3D12_OPTIONS1, (&raw mut waves).cast(), size_of_val(&waves) as u32) }.ok()?;
    (waves.WaveLaneCountMin <= 32 && waves.WaveLaneCountMax >= 32).then_some(gpu)
}

/// The grain changes a patch by about 27 % from frame to frame.
#[test]
fn grain_does_not_come_through_at_rest_or_while_the_view_moves() {
    let Some(gpu) = card() else { return };
    for step in [0.0, 1.0, 3.0] {
        let all = unrest(&gpu, ours(), 4, step);
        println!("{step} pixels a frame: {all:.4?}");
        for [change, level] in all {
            assert!(change < 0.06 && (0.9..1.1).contains(&level), "{step} pixels a frame: {all:?}");
        }
    }
}

#[test]
fn light_that_goes_on_or_off_is_followed_within_a_second() {
    let Some(gpu) = card() else { return };
    // (Large enough to have like pixels further off, as a wall in a room has.)
    let mut wall = Wall::seen_from(&gpu, ours(), 4, CEILING, REACH, [0.0; 2], 0.0);
    let mut n = 0;
    let mut run = |level: f32, frames: u32| {
        let mut last = [0.0; 3];
        for _ in 0..frames {
            n += 1;
            last = wall.draw(&grain(CEILING, n, level)).map(|l| spotted(&l)[1]);
        }
        last
    };
    let calm = run(1.0, 40);
    // (Eight brighter frames one after the other, and longer dark than the 32 frames after which the rays come round: a small lamp is hit in few of them.)
    let on = run(8.0, 20);
    let off = run(0.2, 60);
    println!("{calm:?} {on:?} {off:?}");
    assert!(on.iter().all(|v| (5.6..9.6).contains(v)), "{on:?}");
    assert!(off.iter().all(|v| (0.1..0.4).contains(v)), "{off:?}");
}

#[test]
fn what_is_no_number_does_not_stay() {
    let Some(gpu) = card() else { return };
    let mut wall = Wall::new(&gpu, ours(), 4, 0.0);
    for n in 0..12 {
        let mut light = grain(SIZE, n, 1.0);
        if n == 6 {
            let middle = light.len() / 2;
            light[middle + 20] = f([f32::NAN, 1.0, 1.0, 1.0]);
            light[middle + 30] = f([f32::INFINITY; 4]);
        }
        let seen = wall.draw(&light);
        assert!(seen.iter().flatten().all(|v| v.is_finite() && (0.0..4.0).contains(v)), "frame {n}");
    }
}

/// The original, whether the replacement was selected for this run or not.
fn packed_light() -> Vec<u8> {
    let pack = super::super::pack::Pack::open(&super::super::pack::tests::real()).unwrap();
    let code = pack.program(LIGHT, super::Stage::Compute).unwrap().code;
    let old = if *code == *ours() { pack.alternate(LIGHT, super::Stage::Compute, &code).unwrap() } else { code };
    assert!(super::of_with(LIGHT, super::Stage::Compute, &old, false) == Some(ours()));
    old.to_vec()
}

/// The material's words, the same for every pixel: the sway's bit, the class of leaves, both, or neither.
const SWAYS: u32 = 8;
const LEAF: u32 = 3;

/// The matte light of thin cover of that material that the view rests on, as foliage is: every square of 2 x 2 pixels at another depth than those two
/// pixels off. Its change from frame to frame as a share of it, its level, and all of it.
fn of_cover(gpu: &Gpu, code: &[u8], material: u32) -> (f32, f32, Vec<Vec<f32>>) {
    let mut wall = Wall::new(gpu, code, 4, 0.0);
    fill(gpu, SIZE, &wall.read[5], true, &vec![[0, material, 0, 0]; (SIZE[0] * SIZE[1]) as usize]);
    fill(gpu, SIZE, &wall.read[0], false, &lit(SIZE, |x, y| [0.5, 0.6, 0.7, 0.8][(x / 2 % 2 + 2 * (y / 2 % 2)) as usize]));
    let all: Vec<Vec<f32>> = (0..60).map(|n| wall.draw(&grain(SIZE, n, 1.0))[0].clone()).collect();
    let steps: Vec<f32> = all[20..].windows(2).map(|w| inner(&w[0]).zip(inner(&w[1])).map(|(a, b)| (a - b).abs()).sum::<f32>() / inner(&w[0]).count() as f32).collect();
    let level = all[20..].iter().map(|now| mean(now)).sum::<f32>() / (all.len() - 20) as f32;
    (steps.iter().sum::<f32>() / steps.len() as f32 / level, level, all)
}

/// (A solid surface whose like pixels share their grain gains next to nothing: there the floor's own guard takes it for a change of light.)
#[test]
fn what_sways_is_calm_and_steadier_leaves_change_nothing_else() {
    let Some(gpu) = card() else { return };
    for material in [SWAYS, LEAF, LEAF | SWAYS] {
        let (steadier, level, _) = of_cover(&gpu, super::LIGHT_LEAVES, material);
        assert!(steadier < 0.04 && (0.9..1.1).contains(&level), "material {material}: {steadier} {level}");
        // (Without LEAF_FRAMES 0.106.)
        for code in [ours(), super::LIGHT_SHORT] {
            let (calm, level, _) = of_cover(&gpu, code, material);
            println!("material {material}: {calm:.4}, with steadier leaves {steadier:.4}");
            assert!(calm < 0.012 && (0.9..1.1).contains(&level), "material {material}: {calm} {level}");
        }
    }
    assert!(of_cover(&gpu, super::LIGHT_LEAVES, 0).2 == of_cover(&gpu, ours(), 0).2, "what does not sway is as before");
}

#[test]
fn light_that_goes_on_or_off_is_followed_by_what_sways() {
    let Some(gpu) = card() else { return };
    for code in [ours(), super::LIGHT_SHORT] {
        let mut wall = Wall::new(&gpu, code, 4, 0.0);
        fill(&gpu, SIZE, &wall.read[5], true, &vec![[0, LEAF | SWAYS, 0, 0]; (SIZE[0] * SIZE[1]) as usize]);
        let mut n = 0;
        let mut run = |level: f32, frames: u32| {
            let mut last = 0.0;
            for _ in 0..frames {
                n += 1;
                last = mean(&wall.draw(&grain(SIZE, n, level))[0]);
            }
            last
        };
        // (Six tenths of the way in a third of a second, near nine in one and a half; a single frame of other light is a lamp that few rays meet.)
        let mut last = run(1.0, 90);
        assert!((0.9..1.1).contains(&last), "{last}");
        for level in [4.0, 0.25] {
            let way = [12, 36].map(|frames| (run(level, frames) - last) / (level - last));
            println!("to {level}: {way:.2?}");
            assert!(way[0] > 0.6 && way[1] > 0.85, "to {level}: {way:?}");
            last = run(level, 60);
        }
        let hit = run(last * 4.0, 1);
        assert!(hit < last * 1.4, "one frame of light: {last} {hit}");
    }
}

/// A room of what sways or counts as it, and a lamp in it.
const ROOM: [u32; 2] = [640, 384];
/// So many frames after the lamp went on or out the room is looked at.
const DARK: [u32; 5] = [8, 16, 32, 64, 128];
/// The most grain there may be 8 and 16 frames after a door has opened or closed.
const GRAIN: f32 = 0.05;

/// The probes' luck in frame `n`: another one for every 32 pixels, even between them, and more often too dark than too bright. `wild`: how far apart, 0.58
/// times that in natural logarithms.
fn luck(n: u32, wild: f32) -> Vec<f32> {
    let one = |x: u32, y: u32| {
        let mut h = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77) ^ n.wrapping_mul(0xc2b2_ae3d);
        let mut sum = 0.0;
        for _ in 0..4 {
            h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d) ^ 0x5bd1_e995;
            sum += (h >> 8) as f32 / 16_777_216.0 - 0.5;
        }
        // (Near a normal one with a deviation of 0.58; the mean of what comes out is 1.)
        (wild * sum - 0.167 * wild * wild).exp()
    };
    let across = ROOM[0] / 32 + 1;
    let all: Vec<f32> = (0..=ROOM[1] / 32).flat_map(|y| (0..across).map(move |x| one(x, y))).collect();
    let mut out = Vec::with_capacity((ROOM[0] * ROOM[1]) as usize);
    for y in 0..ROOM[1] {
        let (row, fy) = ((y / 32 * across) as usize, (y % 32) as f32 / 32.0);
        for x in 0..ROOM[0] as usize {
            let (at, fx) = (row + x / 32, (x % 32) as f32 / 32.0);
            let below = at + across as usize;
            out.push((all[at] * (1.0 - fx) + all[at + 1] * fx) * (1.0 - fy) + (all[below] * (1.0 - fx) + all[below + 1] * fx) * fy);
        }
    }
    out
}

/// The room after the lamp went out, or on: for each of DARK how uneven it is within 48 pixels, how far it still is from its new light, and the picture
/// as a share of that light. The probes themselves take a while to see it: `slow` frames for the most of it.
fn lamp_turned(gpu: &Gpu, code: &[u8], on: bool, slow: f32, wild: f32) -> Vec<(f32, f32, Vec<f32>)> {
    let mut room = Wall::seen_from(gpu, code, 4, ROOM, [0.8, 0.48], [0.0; 2], 0.0);
    fill(gpu, ROOM, &room.read[5], true, &vec![[0, LEAF, 0, 0]; (ROOM[0] * ROOM[1]) as usize]);
    // Eight times the room's own light under the lamp, a fifth of it on top at the far end.
    let lamp: Vec<f32> = (0..ROOM[0] * ROOM[1]).map(|p| ((p % ROOM[0]) as f32 - 90.0, (p / ROOM[0]) as f32 - 190.0)).map(|(x, y)| 0.4 / (1.0 + (x * x + y * y) / 9000.0)).collect();
    // (As the probes' own: the same rays again after 32 frames.)
    let lucks: Vec<Vec<f32>> = std::thread::scope(|s| (0..32).map(|n| s.spawn(move || luck(n, wild))).collect::<Vec<_>>().into_iter().map(|t| t.join().unwrap()).collect());
    let light = |n: u32, on: f32| lamp.iter().zip(&lucks[(n % 32) as usize]).map(|(lamp, luck)| f([(0.05 + on * lamp) * luck; 4])).collect::<Vec<_>>();
    let [before, after] = if on { [0.0, 1.0] } else { [1.0, 0.0] };
    (0..70).for_each(|n| drop(room.draw(&light(n, before))));
    let mut all = Vec::new();
    for n in 1..=DARK[DARK.len() - 1] {
        let lamps = after + (before - after) * (-(n as f32) / slow).exp();
        let now = room.draw(&light(70 + n, lamps))[0].clone();
        if !DARK.contains(&n) { continue }
        let now: Vec<f32> = now.iter().zip(&lamp).map(|(v, lamp)| v / (0.05 + lamps * lamp)).collect();
        let at = |x: u32, y: u32| now[(y * ROOM[0] + x) as usize];
        let (mut uneven, mut left, mut count) = (0.0, 0.0, 0.0);
        for by in (48..ROOM[1] - 96).step_by(48) {
            for bx in (48..ROOM[0] - 96).step_by(48) {
                // (Means of 4 by 4 pixels, against the plane through them: a slope is no pattern.)
                let v: Vec<(f32, f32, f32)> = (0..144).map(|k| (k % 12, k / 12)).map(|(i, j)| ((0..16).map(|q| at(bx + i * 4 + q % 4, by + j * 4 + q / 4)).sum::<f32>() / 16.0, i as f32 - 5.5, j as f32 - 5.5)).collect();
                let m = v.iter().map(|v| v.0).sum::<f32>() / 144.0;
                let [sx, sy] = [v.iter().map(|v| v.0 * v.1).sum::<f32>() / 1716.0, v.iter().map(|v| v.0 * v.2).sum::<f32>() / 1716.0];
                uneven += (v.iter().map(|v| (v.0 - m - sx * v.1 - sy * v.2).powi(2)).sum::<f32>() / 144.0).sqrt() / m;
                left += (m - 1.0).abs();
                count += 1.0;
            }
        }
        all.push((uneven / count, left / count, now));
    }
    all
}

/// Each place of what sways goes by those around it too: together they must not make a pattern of their own while the light changes.
#[test]
fn a_lamp_that_goes_on_or_out_leaves_no_spots() {
    let one = |code: &[u8], on: bool| {
        let Some(gpu) = card() else { return };
        let uneven: Vec<f32> = lamp_turned(&gpu, code, on, 30.0, 0.25).iter().map(|a| a.0).collect();
        println!("on {on}: uneven {uneven:.3?}");
        // (0.060 where what had begun anew went on with those around it.)
        assert!(uneven.iter().all(|v| *v < 0.03), "on {on}: {uneven:?}");
    };
    std::thread::scope(|s| {
        s.spawn(|| one(super::LIGHT_SHORT, false));
        s.spawn(|| one(super::LIGHT_SHORT, true));
        s.spawn(|| one(ours(), false));
    });
}

/// How far single pixels are off the mean of the five by five around them, where the light is the same: as a share of it.
fn single(now: &[f32]) -> f32 {
    let at = |x: u32, y: u32| now[(y * ROOM[0] + x) as usize];
    let all: Vec<f32> = (24..ROOM[1] - 24).step_by(3).flat_map(|y| (24..ROOM[0] - 24).step_by(3).map(move |x| (x, y))).map(|(x, y)| {
        let mean = (0..25).map(|k| at(x + k % 5 - 2, y + k / 5 - 2)).sum::<f32>() / 25.0;
        (at(x, y) / mean - 1.0).powi(2)
    }).collect();
    (all.iter().sum::<f32>() / all.len() as f32).sqrt()
}

/// A door opens or closes: what sways lets go of the old light together, not each pixel in a frame of its own with old and new side by side.
#[test]
fn a_door_leaves_no_grain_on_what_sways() {
    let one = |opens: bool| {
        let Some(gpu) = card() else { return };
        let mut room = Wall::seen_from(&gpu, super::LIGHT_SHORT, 4, ROOM, [0.8, 0.48], [0.0; 2], 0.0);
        fill(&gpu, ROOM, &room.read[5], true, &vec![[0, LEAF, 0, 0]; (ROOM[0] * ROOM[1]) as usize]);
        // Six times the room's own light beside the door, a third of that on top at the far end.
        let door = |p: usize| 0.3 / (1.0 + (p % ROOM[0] as usize) as f32 / 320.0);
        let lit = |n: u32, open: f32| held(&gpu, &luck(n % 32, 0.25).iter().enumerate().map(|(p, luck)| f([(0.06 + open * door(p)) * luck; 4])).collect::<Vec<_>>());
        let [before, after] = if opens { [0.0, 1.0] } else { [1.0, 0.0] };
        let rest: Vec<ID3D12Resource> = (0..32).map(|n| lit(n, before)).collect();
        (0..96).for_each(|n| room.go_on(&rest[n % 32]));
        for n in 1..=16 {
            room.go_on(&lit(n, after + (before - after) * (-(n as f32) / 2.0).exp()));
            if n % 8 != 0 { continue }
            let now: Vec<f32> = room.seen(LIGHTS[0]).iter().enumerate().map(|(p, v)| v / (0.06 + after * door(p))).collect();
            let [grain, off] = [single(&now), now.iter().map(|v| (v - 1.0).abs()).sum::<f32>() / now.len() as f32];
            println!("opens {opens}, {n} frames on: grain {grain:.3}, off the new light {off:.2}");
            assert!(grain < GRAIN, "opens {opens}, {n} frames on: {grain}");
        }
    };
    std::thread::scope(|s| [true, false].map(|opens| s.spawn(move || one(opens))).map(|t| t.join().unwrap()));
}

/// The waves (radians a pixel) that the sixteen places around one hand on to each other best: stripes 16 pixels apart, and a checkerboard of single ones.
const WAVES: [[f32; 2]; 2] = [[-0.3560, 0.1623], [-2.7855, 2.9793]];

/// How much of these waves is left in what is kept 260 frames after the light itself is even again.
fn waves_left(gpu: &Gpu, code: &[u8]) -> [f32; 2] {
    let mut room = Wall::seen_from(gpu, code, 4, SIZE_AT_REST, [0.8, 0.8], [0.0; 2], 0.0);
    fill(gpu, SIZE_AT_REST, &room.read[5], true, &vec![[0, LEAF, 0, 0]; (SIZE_AT_REST[0] * SIZE_AT_REST[1]) as usize]);
    let turn = |[kx, ky]: [f32; 2], x: u32, y: u32| kx * x as f32 + ky * y as f32;
    // (All of it goes up and down by a little: whether a history grows is drawn by the light itself, and by the very same light it is always the same draw.)
    let light = |by: f32| (0..16).map(|n| 0.2 + 0.0003 * n as f32).map(|all| lit(SIZE_AT_REST, |x, y| all * (1.0 + by * WAVES.iter().map(|w| turn(*w, x, y).cos()).sum::<f32>()))).collect::<Vec<_>>();
    let waves = light(0.08);
    let [on, off] = [&waves, &light(0.0)].map(|l| l.iter().map(|l| held(gpu, l)).collect::<Vec<_>>());
    let seen = |room: &Wall| {
        let now = room.seen(LIGHTS[0]);
        let mean = now.iter().sum::<f32>() / now.len() as f32;
        WAVES.map(|w| {
            let [mut a, mut b] = [0.0; 2];
            // (Far enough from the edges for all the places.)
            for (x, y) in (120..SIZE_AT_REST[1] - 120).flat_map(|y| (120..SIZE_AT_REST[0] - 120).map(move |x| (x, y))) {
                let v = now[(y * SIZE_AT_REST[0] + x) as usize] - mean;
                a += v * turn(w, x, y).cos();
                b += v * turn(w, x, y).sin();
            }
            a.hypot(b)
        })
    };
    // Only a whole history goes by the places around it.
    room.draw(&waves[0]);
    (0..160).for_each(|n| room.go_on(&on[n * 7 % 16]));
    let before = seen(&room);
    (0..260).for_each(|n| room.go_on(&off[n * 7 % 16]));
    let after = seen(&room);
    [after[0] / before[0], after[1] / before[1]]
}

const SIZE_AT_REST: [u32; 2] = [384, 384];

/// What each place of what sways takes from those around it comes back to it: at rest that must fade, or stripes grow over a room for as long as the view
/// stands still.
#[test]
fn a_pattern_fades_in_a_room_at_rest() {
    let Some(gpu) = card() else { return };
    let left = waves_left(&gpu, super::LIGHT_SHORT);
    println!("left of the waves: {left:.3?}");
    // (1.5 times as much as before, and growing, where three quarters of a step went by the places around.)
    assert!(left.iter().all(|v| *v < 0.5), "{left:?}");
}

/// A normal as the title packs it: twelve bits a direction, `at` the octahedron's from -1 to 1.
fn facing(at: [f32; 2]) -> Texel {
    let [x, y] = at.map(|v| ((v + 1.0) * 2047.5) as u32);
    f([x & 255, x >> 8 | (y & 15) << 4, y >> 4, 0].map(|b| (b as f32 + 0.25) / 255.0))
}

/// How unquiet a green wall with the class of a plain one is, at rest: leaves of three pixels, each facing elsewhere, and every frame's jitter puts another
/// one into some of the pixels. As a share of the light, from frame to frame.
fn leafy_unrest(gpu: &Gpu, code: &[u8]) -> f32 {
    const WAYS: [[f32; 2]; 5] = [[0.0, 0.0], [0.5, 0.0], [-0.5, 0.0], [0.0, 0.5], [0.0, -0.5]];
    let leaves = |n: u32| {
        let [dx, dy] = [n * 7 % 3 % 2, n * 5 % 4 / 2];
        let way = |x: u32, y: u32| {
            let h = ((x + dx) / 3).wrapping_mul(0x9e37_79b1) ^ ((y + dy) / 3).wrapping_mul(0x85eb_ca77);
            WAYS[((h ^ h >> 15).wrapping_mul(0x2c1b_3c6d) >> 16) as usize % 5]
        };
        (0..SIZE[1]).flat_map(|y| (0..SIZE[0]).map(move |x| (x, y))).map(|(x, y)| facing(way(x, y))).collect::<Vec<_>>()
    };
    let mut wall = Wall::new(gpu, code, 4, 0.0);
    let (mut last, mut change, mut level) = (Vec::new(), 0.0, 0.0);
    for n in 0..160 {
        fill(gpu, SIZE, &wall.read[2], false, &leaves(n));
        let [now, ..] = wall.draw(&grain(SIZE, n, 1.0));
        if n > 100 {
            change += inner(&now).zip(inner(&last)).map(|(a, b): (f32, f32)| (a - b).abs()).sum::<f32>();
            level += inner(&now).sum::<f32>();
        }
        last = now;
    }
    change / level
}

/// The title counts some plants as walls: they are told by how their leaves face.
#[test]
fn a_green_wall_with_the_class_of_a_plain_one_is_calm() {
    let Some(gpu) = card() else { return };
    let ours = leafy_unrest(&gpu, super::LIGHT_SHORT);
    println!("a green wall: {ours:.4}");
    // (0.155 where they were left to the title, 0.022 now.)
    assert!(ours < 0.04, "{ours}");
}

/// Programs by name, against each other: `LIGHT_CODES="one=<file>;two=<file>"`, their pictures to `LIGHT_PICS`.
#[test]
#[ignore = "for looking at"]
fn lamp_turned_side_by_side() {
    let Some(gpu) = card() else { return };
    for code in std::env::var("LIGHT_CODES").unwrap().split(';') {
        let (name, file) = code.split_once('=').unwrap();
        let [wild, slow] = [("LIGHT_WILD", 0.25), ("LIGHT_SLOW", 30.0)].map(|(v, or)| std::env::var(v).ok().and_then(|v| v.parse().ok()).unwrap_or(or));
        let all = lamp_turned(&gpu, &std::fs::read(file).unwrap(), std::env::var("LIGHT_ON").is_ok(), slow, wild);
        println!("{name}: frames after {DARK:?}: uneven {:.3?}, off by {:.2?}", all.iter().map(|a| a.0).collect::<Vec<_>>(), all.iter().map(|a| a.1).collect::<Vec<_>>());
        if let Ok(to) = std::env::var("LIGHT_PICS") {
            for (n, a) in DARK.iter().zip(&all) {
                std::fs::write(format!("{to}/{name}-{n}.raw"), a.2.iter().flat_map(|v| v.to_le_bytes()).collect::<Vec<_>>()).unwrap();
            }
        }
    }
}

/// The same with the program the pack has.
#[test]
#[ignore = "needs the pack of the game's programs"]
fn the_packs_own_lets_more_of_it_through() {
    let Some(gpu) = card() else { return };
    let old = packed_light();
    for step in [0.0, 1.0, 3.0] {
        let [old, new] = [unrest(&gpu, &old, 8, step), unrest(&gpu, ours(), 4, step)];
        println!("{step} pixels a frame, the pack's: {old:.4?}, ours: {new:.4?}");
        assert!(new.iter().zip(&old).all(|(new, old)| new[0] * 2.0 < old[0]));
    }
}

/// A shoe just above the road. The view moves a pixel, the shoe another pixel. Its dark edge is within the
/// ordinary 5% depth tolerance of the road. Farther right the full-size tap is road but the rounded half-size
/// writer was a tyre (different depth), another material, or the road itself (control).
///
/// The road is looked at in the frame after: one bright frame alone may be a probe's stray hit.
fn contacts(gpu: &Gpu, code: &[u8], group: u32) -> (f32, [u32; 3]) {
    let mut wall = Wall::new(gpu, code, group, 1.0);
    let width = SIZE[0] as usize;
    let count = width * SIZE[1] as usize;
    let old = lit(SIZE, |x, _| if x < 96 { 0.45 } else { 1.0 });
    wall.draw(&old);
    let mut meta = vec![[7; 4]; count];
    for row in meta.chunks_exact_mut(width) {
        row[132] = [7 | 64; 4];
    }
    fill(gpu, SIZE, &wall.written[0][1], true, &meta);
    fill(gpu, SIZE, &wall.written[0][0], false, &lit(SIZE, |x, _| if x == 128 { -NEAR } else { -FAR }));
    let shoe = |x| (66..=72).contains(&x);
    let depth = lit(SIZE, |x, _| if shoe(x) { 1.0 - 0.5 / 0.97 } else { 0.5 });
    fill(gpu, SIZE, &wall.read[0], false, &depth);
    let motion: Vec<_> = (0..count).map(|i| f([if shoe((i % width) as u32) { 0.0 } else { 1.0 / width as f32 }, 0.0, 0.0, 0.0])).collect();
    fill(gpu, SIZE, &wall.read[6], false, &motion);
    fill(gpu, SIZE, &wall.read[18], true, &vec![[65535; 4]; count]);
    let new = lit(SIZE, |x, _| if shoe(x) { 0.0 } else { 1.0 });
    wall.draw(&new);
    let half = wall.seen(HALF.1);
    let [diffuse, ..] = wall.draw(&new);
    (diffuse[16 * width + 64], [128, 132, 136].map(|x| half[8 * width + x / 2].to_bits()))
}

#[test]
fn a_moving_shoe_and_an_uncovered_half_pixel_leave_no_dark_edge() {
    let Some(gpu) = card() else { return };
    let (road, half) = contacts(&gpu, ours(), 4);
    println!("road {road}, half {half:?}");
    assert!((road - 1.0).abs() < 0.01);
    assert_eq!(&half[..2], &[65535, 65535]);
    assert!(half[2] > 0 && half[2] < 65535);
}

/// Somebody stands or sits on the road and sways `sways` pixels a frame, less than what counts as moving by itself. `light`: how bright the road is in
/// a frame, at a pixel. What the matte light of the road beside them is in each frame.
fn beside_somebody(gpu: &Gpu, code: &[u8], sways: f32, frames: u32, light: impl Fn(u32, u32, u32) -> f32) -> Vec<Vec<f32>> {
    let mut wall = Wall::new(gpu, code, 4, 0.0);
    let width = SIZE[0] as usize;
    let body = |x: u32| (66..=72).contains(&x);
    fill(gpu, SIZE, &wall.read[0], false, &lit(SIZE, |x, _| if body(x) { 1.0 - 0.5 / 0.97 } else { 0.5 }));
    (0..frames)
        .map(|n| {
            // To one side and back.
            let by = if n % 2 == 0 { sways } else { -sways } / SIZE[0] as f32;
            let moved: Vec<Texel> = (0..SIZE[1]).flat_map(|_| 0..SIZE[0]).map(|x| f([if body(x) { by } else { 0.0 }, 0.0, 0.0, 0.0])).collect();
            fill(gpu, SIZE, &wall.read[6], false, &moved);
            let [matte, ..] = wall.draw(&lit(SIZE, |x, y| light(n, x, y)));
            let beside = (4..SIZE[1] as usize - 4).flat_map(|y| (44..96).filter(|x| !(62..=76).contains(x)).map(move |x| y * width + x));
            beside.map(|at| matte[at]).collect()
        })
        .collect()
}

/// By how much it changes from frame to frame once the history is whole, as a share of the light, and how bright it is.
fn flicker(all: &[Vec<f32>]) -> [f32; 2] {
    let all = &all[60..];
    let level = all.iter().flatten().sum::<f32>() / all.iter().flatten().count() as f32;
    let steps: Vec<f32> = all.windows(2).flat_map(|w| w[0].iter().zip(&w[1]).map(|(a, b)| (a - b).abs())).collect();
    [steps.iter().sum::<f32>() / steps.len() as f32 / level, level]
}

/// The grain, and in one patch of six light that a probe hit or missed by chance: more than twice as much, or less than half.
fn strays(n: u32, x: u32, y: u32) -> f32 {
    let chance = (grain_at(n ^ 0x5555, x, y) - 0.6) / 0.8 * 12.0;
    grain_at(n, x, y) * if chance < 1.0 { 2.5 } else if chance < 2.0 { 0.4 } else { 1.0 }
}

#[test]
fn the_grain_beside_somebody_who_hardly_moves_is_no_shadow_that_went() {
    let Some(gpu) = card() else { return };
    for (name, light) in [("grain", grain_at as fn(u32, u32, u32) -> f32), ("strays", strays)] {
        let [still, sways] = [0.0, 1.0].map(|by| flicker(&beside_somebody(&gpu, ours(), by, 160, light)));
        println!("{name}, beside somebody still: {still:.4?}, swaying: {sways:.4?}");
        assert!(sways[0] < 0.02 && (sways[1] / still[1] - 1.0).abs() < 0.02, "{name}, still: {still:?}, swaying: {sways:?}");
    }
}

/// What the frames after keep of a shade that somebody close by cast and that is gone, as a share.
#[test]
fn a_shade_that_went_beside_somebody_who_hardly_moves_goes_within_a_few_frames() {
    let Some(gpu) = card() else { return };
    let without = beside_somebody(&gpu, ours(), 1.0, 66, grain_at);
    for (was, after, most) in [(0.35, 2, 0.35), (0.6, 8, 0.25)] {
        let with = beside_somebody(&gpu, ours(), 1.0, 66, |n, x, y| grain_at(n, x, y) * if n < 50 { was } else { 1.0 });
        let (without, with) = (&without[49 + after], &with[49 + after]);
        let left = without.iter().zip(with).map(|(a, b)| a - b).sum::<f32>() / with.len() as f32 / (1.0 - was);
        println!("a shade of {was}, {after} frames after: {left:.3}");
        assert!(left < most, "a shade of {was}, {after} frames after: {left}");
    }
}

// ---- A far ceiling beside a small lamp ------------------------------------------------------------------------------------------------------------

const CEILING: [u32; 2] = [256, 128];
/// The jitter comes round after so many frames, and with it the same chance for the same pixel.
const ROUND: u32 = 18;

/// One pixel's light there: most find little of the lamp and a few much of it, each in its own frames of a round.
fn dots(n: u32, x: u32, y: u32) -> f32 {
    let mut h = x.wrapping_mul(0x9e37_79b1) ^ y.wrapping_mul(0x85eb_ca77) ^ (n % ROUND).wrapping_mul(0xc2b2_ae3d);
    for _ in 0..3 {
        h = (h ^ h >> 15).wrapping_mul(0x2c1b_3c6d);
    }
    if h >> 8 & 7 == 0 { 4.5 } else { 0.5 }
}

/// A rough ceiling, lit by `light`, in the frame after so many: its matte and its glossy light.
fn ceiling(gpu: &Gpu, code: &[u8], step: f32, frames: u32, light: impl Fn(u32, u32, u32) -> f32) -> [Vec<f32>; 2] {
    let mut wall = Wall::seen_from(gpu, code, 4, CEILING, REACH, [2.0 * step / CEILING[0] as f32, 0.0], step);
    fill(gpu, CEILING, &wall.read[3], true, &vec![[0x0c; 4]; (CEILING[0] * CEILING[1]) as usize]);
    let mut last = Default::default();
    for n in 0..frames {
        let [matte, glossy, _] = wall.draw(&lit(CEILING, |x, y| light(n, x, y)));
        last = [matte, glossy];
    }
    last
}

/// How much its pixels differ, as a share of their mean, and that mean.
fn spotted(all: &[f32]) -> [f32; 2] {
    let some: Vec<f32> = (32..96).flat_map(|y| (32..128).map(move |x| all[y * CEILING[0] as usize + x])).collect();
    let mean = some.iter().sum::<f32>() / some.len() as f32;
    [(some.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / some.len() as f32).sqrt() / mean, mean]
}

#[test]
fn a_far_ceiling_beside_a_lamp_is_not_full_of_dots() {
    let Some(gpu) = card() else { return };
    for step in [0.0, 1.0] {
        let [matte, glossy] = ceiling(&gpu, ours(), step, 60, dots).map(|l| spotted(&l));
        println!("{step} pixels a frame: matte {matte:.3?}, glossy {glossy:.3?}");
        assert!(matte[0] < 0.12 && glossy[0] < 0.12, "{step} pixels a frame: {matte:?}, {glossy:?}");
        // (The blend's space is not that of the light, so many bright pixels come out somewhat darker.)
        assert!(matte[1] > 0.6 && glossy[1] > 0.5, "{step} pixels a frame: {matte:?}, {glossy:?}");
    }
}

/// The probes of one patch find the lamp for some frames by chance: the ceiling stays as it was. All of it brighter is a lamp that went on.
#[test]
fn one_patch_that_is_brighter_is_chance_and_all_of_it_is_not() {
    let Some(gpu) = card() else { return };
    let middle = (64 * CEILING[0] + 64) as usize;
    let patch = |x: u32, y: u32| x.abs_diff(64) <= 6 && y.abs_diff(64) <= 6;
    let alone = ceiling(&gpu, ours(), 0.0, 68, |n, x, y| grain_at(n, x, y) * if n >= 60 && patch(x, y) { 5.0 } else { 1.0 }).map(|l| l[middle]);
    let all = ceiling(&gpu, ours(), 0.0, 68, |n, x, y| grain_at(n, x, y) * if n >= 60 { 5.0 } else { 1.0 }).map(|l| l[middle]);
    println!("one patch: {alone:.3?}, all: {all:.3?}");
    assert!(alone.iter().all(|v| *v < 1.6), "{alone:?}");
    assert!(all.iter().all(|v| *v > 3.5), "{all:?}");
}

/// The build that is faster on some cards ([`super::LIGHT_STRAIGHT`]) makes the same picture: at rest and under a moving view, with a history that grows
/// and one that is whole, on the rough ceiling and on a smoother wall.
#[test]
fn the_straight_build_makes_the_same_light() {
    let Some(gpu) = card() else { return };
    let apart = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| (a - b).abs() / a.abs().max(0.01)).fold(0.0, f32::max);
    for step in [0.0, 1.0] {
        for frames in [2, 5, 60] {
            let [old, new] = [ours(), super::LIGHT_STRAIGHT].map(|code| ceiling(&gpu, code, step, frames, dots));
            let most = [0, 1].map(|l| apart(&old[l], &new[l]));
            println!("ceiling, {step} pixels a frame, {frames} frames: {most:?}");
            assert!(new[1].iter().any(|v| *v > 0.1) && most.iter().all(|m| *m < 1.0e-3), "{step} {frames}: {most:?}");
        }
        let mut walls = [ours(), super::LIGHT_STRAIGHT].map(|code| Wall::new(&gpu, code, 4, step));
        for n in 0..40 {
            let [old, new] = walls.each_mut().map(|wall| wall.draw(&grain(SIZE, n, 1.0)));
            let most = [0, 1, 2].map(|l| apart(&old[l], &new[l]));
            assert!(most.iter().all(|m| *m < 1.0e-3), "wall, {step} pixels a frame, frame {n}: {most:?}");
        }
    }
}

/// How it does with a ceiling (with `TEQUILA_LIGHT_PROGRAMS`: a list of files too), and with `TEQUILA_LIGHT_COST` what it costs on this card.
#[test]
#[ignore = "a measurement"]
fn what_the_ceiling_costs() {
    let Some(gpu) = card() else { return };
    let mut all = vec![("ours".to_owned(), ours().to_vec())];
    for file in std::env::var("TEQUILA_LIGHT_PROGRAMS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        all.push((file.to_owned(), std::fs::read(file).unwrap()));
    }
    for (name, code) in &all {
        let said = [0.0, 1.0].map(|step| ceiling(&gpu, code, step, 60, dots).map(|l| spotted(&l)));
        println!("{name}: {said:.3?}");
    }
    const SHOWN: [u32; 2] = [2560, 1440];
    const TIMES: u32 = 100;
    for turn in 0..if std::env::var_os("TEQUILA_LIGHT_COST").is_some() { 2 } else { 0 } {
        for (name, code) in &all {
            for (what, light) in [("dots", dots as fn(u32, u32, u32) -> f32), ("even", |_, _, _| 1.0)] {
                let mut wall = Wall::seen_from(&gpu, code, 4, SHOWN, REACH, [0.0; 2], 0.0);
                fill(&gpu, SHOWN, &wall.read[3], true, &vec![[0x0c; 4]; (SHOWN[0] * SHOWN[1]) as usize]);
                (0..2).for_each(|n| drop(wall.draw(&lit(SHOWN, |x, y| light(n, x, y)))));
                // (Whole histories everywhere, as in a view at rest.)
                fill(&gpu, SHOWN, &wall.written[0][1], true, &vec![[7; 4]; (SHOWN[0] * SHOWN[1]) as usize]);
                let took = [1, 1 + TIMES].map(|times| {
                    let start = std::time::Instant::now();
                    wall.again(times);
                    start.elapsed().as_secs_f32() * 1000.0
                });
                println!("{turn}, {what}, {name}: {:.3} ms", (took[1] - took[0]) / TIMES as f32);
            }
        }
    }
}

// ---- A vehicle ------------------------------------------------------------------------------------------------------------------------------------

const ROAD: [u32; 2] = [640, 16];
/// Ten metres off, one of them is 40 pixels.
const ROAD_REACH: [f32; 2] = [0.8, 0.8 * ROAD[1] as f32 / ROAD[0] as f32];
/// The vehicle, nearer than the road behind it, and how far to each side what it does to the road's light goes: in pixels.
const LONG: f32 = 160.0;
const NEAR: f32 = 8.5;
const AROUND: f32 = 20.0;
/// So long after that is over it is asked what is left of it: the first frame without, and those behind.
const AFTER: [u32; 5] = [1, 4, 8, 16, 32];

/// A vehicle drives over a road, `speed` pixels a frame, and the road beside it is `times` as bright. `step`: as in [`Wall::new`], for the road; nearer
/// things pass faster. What the frames of [`AFTER`] have left of that, as a share, in each of the three lights: from a drive with it and one without, in
/// the same grain.
fn left_behind(gpu: &Gpu, code: &[u8], group: u32, speed: f32, step: f32, times: &[f32]) -> Vec<[[f32; AFTER.len()]; 3]> {
    const CALM: u32 = 36;
    // The road that is looked at, by its place in the first frame: on the screen all the time.
    const LOOKED: f32 = 200.0;
    let whole = LONG + 2.0 * AROUND;
    let frames = CALM + ((whole + LOOKED) / speed) as u32 + AFTER[AFTER.len() - 1] + 2;
    let from = step * frames as f32 + 2.0;
    assert!(from + LOOKED < ROAD[0] as f32);
    let drive = |times: f32| {
        let mut wall = Wall::seen_from(gpu, code, group, ROAD, ROAD_REACH, [0.0, 2.0 * step * FAR / ROAD[0] as f32], step);
        (0..frames)
            .map(|n| {
                // Where what it does to the light ends, on the road and on the screen.
                let end = from - whole + (n as f32 - CALM as f32) * speed;
                let end = if n < CALM { -1e6 } else { end - step * n as f32 };
                let place = |x: u32| x as f32 + 0.5 - end;
                let car = |x: u32| (AROUND..AROUND + LONG).contains(&place(x));
                let depth = lit(ROAD, |x, _| 1.0 - FAR / 2.0 / if car(x) { NEAR } else { FAR });
                let moved: Vec<Texel> = (0..ROAD[1])
                    .flat_map(|_| 0..ROAD[0])
                    .map(|x| f([if car(x) { step - speed } else { step } / ROAD[0] as f32, 0.0, 0.0, 0.0]))
                    .collect();
                fill(gpu, ROAD, &wall.read[0], false, &depth);
                fill(gpu, ROAD, &wall.read[6], false, &moved);
                wall.draw(&lit(ROAD, |x, y| grain_at(n, x, y) * if !car(x) && (0.0..whole).contains(&place(x)) { times } else { 1.0 }))
            })
            .collect::<Vec<_>>()
    };
    let without = drive(1.0);
    times
        .iter()
        .map(|&times| {
            let with = drive(times);
            std::array::from_fn(|light| {
                AFTER.map(|after| {
                    let (mut sum, mut count) = (0.0, 0u32);
                    for n in CALM..frames {
                        let end = from - whole + (n as f32 - CALM as f32) * speed;
                        for x in 0..ROAD[0] {
                            let road = x as f32 + 0.5 + step * n as f32;
                            let ago = (end - road) / speed;
                            if (from..from + LOOKED).contains(&road) && ago > (after - 1) as f32 && ago <= after as f32 {
                                for y in 0..ROAD[1] {
                                    let at = (y * ROAD[0] + x) as usize;
                                    sum += (with[n as usize][light][at] - without[n as usize][light][at]) / (times - 1.0);
                                    count += 1;
                                }
                            }
                        }
                    }
                    assert!(count > 100);
                    sum / count as f32
                })
            })
        })
        .collect()
}

/// Darner #1161 / Fidelity `cb003eb0`: a probe pixel (`hasSpec`) must never inherit compensated ray color
/// from a previous frame's ray pixel (`prevDepth > 0`). Valid probe taps (`prevDepth < 0`) still blend.
#[test]
fn probe_specular_history_ignores_previous_ray_pixels() {
    let Some(gpu) = card() else { return };
    for (name, code) in [("steady", ours()), ("short", super::LIGHT_SHORT), ("leaves", super::LIGHT_LEAVES)] {
        let mut wall = Wall::new(&gpu, code, 4, 0.0);
        let pixels = (SIZE[0] * SIZE[1]) as usize;
        // Frame 0: establish valid normal/meta/history state at level 1.0.
        let base = lit(SIZE, |_, _| 1.0);
        let _ = wall.draw(&base);
        // Frame 1 reads written[0]: mark left half as RT ray pixels (+FAR, bright 100.0 specular),
        // right half as probe pixels (-FAR, 4.0 specular).
        let signed_depth: Vec<Texel> = (0..SIZE[1])
            .flat_map(|_| (0..SIZE[0]).map(|x| f([if x < SIZE[0] / 2 { FAR } else { -FAR }; 4])))
            .collect();
        let prev_spec: Vec<Texel> = (0..SIZE[1])
            .flat_map(|_| (0..SIZE[0]).map(|x| f([if x < SIZE[0] / 2 { 100.0 } else { 4.0 }; 4])))
            .collect();
        let prev_turn = ((wall.frame - 1) % 2) as usize;
        fill(&gpu, SIZE, &wall.written[prev_turn][0], WHOLE_WRITES.contains(&0), &signed_depth);
        fill(&gpu, SIZE, &wall.written[prev_turn][9], WHOLE_WRITES.contains(&9), &prev_spec);
        assert_eq!(pixels, signed_depth.len());
        let lights = wall.draw(&base);
        let spec = &lights[1]; // LIGHTS[1] = 9 (prevSpec/outSpec)
        let w = SIZE[0] as usize;
        let h = SIZE[1] as usize;
        let ray_side_max = (4..h - 4)
            .flat_map(|y| (4..w / 2 - 4).map(move |x| spec[y * w + x]))
            .fold(0.0f32, f32::max);
        let edge_max = (4..h - 4)
            .flat_map(|y| (w / 2 - 4..w / 2 + 4).map(move |x| spec[y * w + x]))
            .fold(0.0f32, f32::max);
        let probe_side_mean: f32 = (4..h - 4)
            .flat_map(|y| (w / 2 + 4..w - 4).map(move |x| spec[y * w + x]))
            .sum::<f32>()
            / ((h - 8) * (w / 2 - 8)) as f32;
        assert!(ray_side_max <= 1.01, "{name}: ray pixel leaked into probe history: max={ray_side_max}");
        assert!(edge_max <= 4.01, "{name}: boundary leaked ray color into probe history: max={edge_max}");
        assert!(probe_side_mean > 1.05, "{name}: valid probe history was dropped: mean={probe_side_mean}");
    }
}

/// The pack's own leaves 0.05 of it after four frames, 0.003 after eight and nothing after sixteen (`what_a_vehicle_leaves_beside_the_packs_own`).
#[test]
fn a_vehicle_leaves_no_trail_of_shade_or_light() {
    let Some(gpu) = card() else { return };
    for step in [0.0, 2.0] {
        for (times, left) in [0.6, 3.0].iter().zip(left_behind(&gpu, ours(), 4, 32.0, step, &[0.6, 3.0])) {
            println!("view {step}, light x{times}: {left:.3?}");
            for light in left {
                assert!(light[1] < 0.03 && light[2] < 0.015 && light[3] < 0.008, "view {step}, light x{times}: {left:?}");
            }
        }
    }
}

/// A road seen from above with a lane that a vehicle drives along, and how wide the picture and how many of its pixels a metre are.
struct Lane {
    size: [u32; 2],
    metre: f32,
    /// How far from the vehicle its shade goes, and from where on the road is looked at: in metres.
    shade: f32,
    looked: f32,
}

/// The road beside a lane, further off than a vehicle's own length of shade: how much of a shade of `times` the light is left there, as a share, in the
/// frames of [`AFTER`] once the vehicle and its shade are gone, and by how much a pixel there changes from frame to frame before it comes.
fn left_beside(gpu: &Gpu, code: &[u8], lane: &Lane, times: f32) -> ([f32; AFTER.len()], f32) {
    const CALM: u32 = 40;
    // A third of a metre a frame: 54 km/h at 45 frames a second.
    const SPEED: f32 = 0.333;
    const CAR: [f32; 2] = [4.5, 1.8];
    let [w, h] = lane.size;
    let reach = 5.0 * w as f32 / lane.metre / FAR / 10.0;
    let far = lane.shade;
    // The columns that are looked at: the shade's end passes them all within a few frames.
    let [x0, x1] = [w / 2 - 16, w / 2 + 16];
    let [y0, y1] = [lane.looked, lane.shade - 0.1].map(|m| ((CAR[1] + m) * lane.metre) as u32);
    assert!(y0 + 8 < y1 && y1 < h);
    let start = w as f32 / 2.0 / lane.metre - far - CAR[0] - 0.5;
    let gone = CALM + ((2.0 * far + CAR[0] + 1.0) / SPEED) as u32 + 1;
    let drive = |times: f32| {
        let mut wall = Wall::seen_from(gpu, code, 4, lane.size, [reach, reach * h as f32 / w as f32], [0.0; 2], 0.0);
        (0..gone + AFTER[AFTER.len() - 1])
            .map(|n| {
                let back = if n < CALM { -1e6 } else { start + (n - CALM) as f32 * SPEED };
                let place = |x: u32, y: u32| [(x as f32 + 0.5) / lane.metre - back, (y as f32 + 0.5) / lane.metre];
                let car = |x: u32, y: u32| {
                    let [a, b] = place(x, y);
                    (0.0..CAR[0]).contains(&a) && b < CAR[1]
                };
                let shaded = |x: u32, y: u32| {
                    let [a, b] = place(x, y);
                    ((a - a.clamp(0.0, CAR[0])).powi(2) + (b - CAR[1]).max(0.0).powi(2)).sqrt() < far
                };
                let moved: Vec<Texel> = (0..h)
                    .flat_map(|y| (0..w).map(move |x| (x, y)))
                    .map(|(x, y)| f([if car(x, y) { -SPEED * lane.metre / w as f32 } else { 0.0 }, 0.0, 0.0, 0.0]))
                    .collect();
                fill(gpu, lane.size, &wall.read[0], false, &lit(lane.size, |x, y| 1.0 - FAR / 2.0 / if car(x, y) { NEAR } else { FAR }));
                fill(gpu, lane.size, &wall.read[6], false, &moved);
                let [diffuse, ..] = wall.draw(&lit(lane.size, |x, y| grain_at(n, x, y) * if !car(x, y) && shaded(x, y) { times } else { 1.0 }));
                (y0..y1).flat_map(|y| (x0..x1).map(move |x| (y * w + x) as usize)).map(|at| diffuse[at]).collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    let [with, without] = [drive(times), drive(1.0)];
    let count = with[0].len() as f32;
    let left = AFTER.map(|after| {
        let n = (gone + after - 1) as usize;
        with[n].iter().zip(&without[n]).map(|(a, b)| a - b).sum::<f32>() / count / (times - 1.0)
    });
    let calm = without[(CALM - 8) as usize..CALM as usize]
        .windows(2)
        .map(|f| f[0].iter().zip(&f[1]).map(|(a, b)| (a - b).abs()).sum::<f32>() / count / 7.0)
        .sum();
    (left, calm)
}

const LANES: [(&str, Lane); 2] = [
    // The lane next to it, where nothing was looked for beyond 2.4 metres.
    ("next lane", Lane { size: [960, 320], metre: 40.0, shade: 4.0, looked: 2.6 }),
    // Close to the camera, where nothing was looked for beyond 160 pixels: 1.3 metres here.
    ("close", Lane { size: [1536, 512], metre: 120.0, shade: 2.3, looked: 1.6 }),
];

#[test]
fn a_vehicle_leaves_no_trail_beside_its_lane() {
    let Some(gpu) = card() else { return };
    for (name, lane) in &LANES {
        for times in [0.6, 3.0] {
            let (left, calm) = left_beside(&gpu, ours(), lane, times);
            println!("{name}, light x{times}: {left:.3?}, unrest before {calm:.4}");
            assert!(left[2] < 0.1 && left[3] < 0.05 && left[4] < 0.03, "{name}, light x{times}: {left:?}");
            assert!(calm < 0.03, "{name}: {calm}");
        }
    }
}

/// (`TEQUILA_LIGHT_PROGRAMS`: a list of files.)
#[test]
#[ignore = "a measurement"]
fn what_a_vehicle_leaves_beside_its_lane_with_others() {
    let Some(gpu) = card() else { return };
    for file in std::env::var("TEQUILA_LIGHT_PROGRAMS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        let code = std::fs::read(file).unwrap();
        for (name, lane) in &LANES {
            for times in [0.6, 3.0] {
                println!("{file}, {name}, light x{times}: {:.3?}", left_beside(&gpu, &code, lane, times));
            }
        }
    }
}

/// (With `TEQUILA_LIGHT_PROGRAMS`: other programs too, a list of files. With `TEQUILA_LIGHT_SPEED` one speed alone.)
#[test]
#[ignore = "needs the pack of the game's programs"]
fn what_a_vehicle_leaves_beside_the_packs_own() {
    let Some(gpu) = card() else { return };
    let mut all = vec![("title".to_owned(), packed_light(), 8), ("ours".to_owned(), ours().to_vec(), 4)];
    for file in std::env::var("TEQUILA_LIGHT_PROGRAMS").unwrap_or_default().split(';').filter(|f| !f.is_empty()) {
        all.push((file.rsplit(['/', '\\']).next().unwrap().to_owned(), std::fs::read(file).unwrap(), 4));
    }
    let speed_alone = std::env::var("TEQUILA_LIGHT_SPEED").ok().and_then(|s| s.parse::<f32>().ok());
    for (speed, step) in
        [(32.0, 0.0), (32.0, 2.0), (8.0, 0.0), (8.0, 2.0), (3.0, 0.0)].into_iter().filter(|(s, _)| speed_alone.is_none_or(|a| a == *s))
    {
        for (name, code, group) in &all {
            let times = [0.6, 0.25, 3.0];
            for (times, left) in times.iter().zip(left_behind(&gpu, code, *group, speed, step, &times)) {
                println!("{speed} a frame, view {step}, light x{times}, {name}: {left:.3?}");
            }
        }
    }
    for (name, code, group) in &all {
        println!("contact, {name}: {:?}", contacts(&gpu, code, *group));
        for step in [0.0, 3.0] {
            println!("flash, view {step}, {name}: {:.4?}", unrest(&gpu, code, *group, step));
        }
    }
}

/// A small lamp that a patch of the wall sees in one of sixteen frames, the same ones in every round of 32, and a hundred times as bright as the rest. It must
/// neither come and go nor leave dots, and be as bright as with a memory that nothing cuts.
#[test]
fn a_lamp_that_few_rays_hit_neither_flickers_nor_leaves_dots() {
    let Some(gpu) = card() else { return };
    let mut wall = Wall::seen_from(&gpu, ours(), 4, CEILING, REACH, [0.0; 2], 0.0);
    let light = |n: u32, x: u32, y: u32| if grain_at(n % 32, x, y) < 0.65 { 10.0 } else { 0.1 };
    let all: Vec<_> = (0..256).map(|n| wall.draw(&lit(CEILING, |x, y| light(n, x, y)))[0].clone()).collect();
    let (mut mean, mut unrest) = (0.0, 0.0);
    for at in (32..96).flat_map(|y| (32..128).map(move |x| y * CEILING[0] as usize + x)) {
        let round = all[224..].iter().map(|m| m[at]);
        let middle = round.clone().sum::<f32>() / 32.0;
        mean += middle / 6144.0;
        unrest += (round.map(|v| (v - middle).powi(2)).sum::<f32>() / 32.0).sqrt() / 6144.0;
    }
    let dots = spotted(&all[255])[0];
    println!("unrest {:.3}, dots {dots:.3}, mean {mean:.3}", unrest / mean);
    assert!(unrest < 0.12 * mean && dots < 0.6 && (0.2..0.45).contains(&mean), "{unrest} {dots} {mean}");
}

/// Thin bars before a wall, seen as the upscaler wants it: shifted within a pixel in every frame, so a pixel shows now a bar and now the wall. `flags`: the
/// bars' kind; `step`: how many pixels the view moves on in a frame, `sways`: how many the bars swing to a side. `light` by frame, whether it is a bar, and place. What the last 32 frames show of the wall and of the bars.
fn bars(gpu: &Gpu, code: &[u8], flags: u32, [step, sways]: [f32; 2], frames: u32, light: impl Fn(u32, bool, u32, u32) -> f32) -> [[f32; 2]; 2] {
    let mut wall = Wall::seen_from(gpu, code, 4, CEILING, REACH, [2.0 * step / CEILING[0] as f32, 0.0], step);
    let swung = |n: u32| sways * (n as f32 * 0.13).sin();
    let halton = |mut i: u32| { let (mut f, mut r) = (1.0f32, 0.0f32); while i > 0 { f /= 2.0; r += f * (i % 2) as f32; i /= 2; } r };
    let size = (CEILING[0] * CEILING[1]) as usize;
    let mut sums = vec![[[0.0f64; 3]; 2]; size];
    for n in 0..frames {
        let shift = halton(n % 72 + 1);
        // (A bar of 1.4 pixels in every 9.3, slanted.)
        let bar = |x: u32, y: u32| (x as f32 + shift + step * n as f32 - swung(n) + 0.23 * y as f32).rem_euclid(9.3) < 1.4;
        let texels = |at: &dyn Fn(bool) -> Texel| -> Vec<Texel> { (0..CEILING[1]).flat_map(|y| (0..CEILING[0]).map(move |x| (x, y))).map(|(x, y)| at(bar(x, y))).collect() };
        fill(gpu, CEILING, &wall.read[0], false, &texels(&|b| f([1.0 - FAR / 2.0 / if b { 6.0 } else { FAR }; 4])));
        fill(gpu, CEILING, &wall.read[3], true, &texels(&|b| [if b { flags } else { 0x0c }, if b { flags } else { 0 }, 0x0c, 0x0c].map(|v| v)));
        let swing = swung(n.max(1) - 1) - swung(n);
        fill(gpu, CEILING, &wall.read[6], false, &texels(&|b| f([(step + if b { swing } else { 0.0 }) / CEILING[0] as f32, 0.0, 0.0, 0.0])));
        let seen = wall.draw(&lit(CEILING, |x, y| light(n % 32, bar(x, y), x, y)))[0].clone();
        if n + 64 >= frames {
            for (i, v) in seen.iter().enumerate() {
                let (x, y) = (i as u32 % CEILING[0], i as u32 / CEILING[0]);
                if (32..224).contains(&x) && (32..96).contains(&y) {
                    let s = &mut sums[i][usize::from(bar(x, y))];
                    s[0] += 1.0; s[1] += f64::from(*v); s[2] += f64::from(*v).powi(2);
                }
            }
        }
    }
    [0, 1].map(|kind| {
        let (mut mean, mut unrest, mut count) = (0.0, 0.0, 0.0);
        // (Only pixels that show both, for the wall too: the edges.)
        for s in sums.iter().filter(|s| s[0][0] > 4.0 && s[1][0] > 4.0) {
            let [n, a, b] = s[kind];
            mean += a / n; unrest += (b / n - (a / n).powi(2)).max(0.0).sqrt(); count += 1.0;
        }
        [(unrest / mean) as f32, (mean / count) as f32]
    })
}

/// The upscaler's shift alone must not make an edge forget its light, at rest or while the view moves, and what the bar has must not come onto the wall.
#[test]
fn thin_edges_keep_their_light_while_the_picture_shifts() {
    let Some(gpu) = card() else { return };
    for moves in [[0.0, 0.0], [0.37, 0.0]] {
        let same = bars(&gpu, ours(), 0, moves, 130, |n, _, x, y| if grain_at(n, x, y) < 1.0 { 1.0 } else { 0.1 });
        let apart = bars(&gpu, ours(), 0, moves, 70, |_, bar, _, _| if bar { 4.0 } else { 0.5 });
        println!("{moves:?}: {same:.3?}, {apart:.3?}");
        assert!(same.iter().all(|v| v[0] < 0.05), "{moves:?}: {same:?}");
        assert!((apart[0][1] - 0.5).abs() < 0.03 && (apart[1][1] - 4.0).abs() < 0.2, "{moves:?}: {apart:?}");
    }
}
