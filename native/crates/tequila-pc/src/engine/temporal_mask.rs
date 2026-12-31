//! The mask of Focus mode under the engine's own upscaler, when that shows more pixels than are drawn. `LARP_TEMPORAL_MASK=0` leaves the game's
//! code as it is.
//!
//! While a mode marks people and things in the picture, the engine keeps a mask of them beside it, in two textures. The passes behind the upscaler
//! read the pair that is as large as the upscaler's picture. The upscaler's own program (title+0x28f1ea0) writes the mask as well, at the pixels of
//! that picture. Where the two sizes are the same it writes that very pair. Where they are not, the engine binds another pair in its place
//! (title+0x12762b8), as large as what is drawn: all beyond is lost, what is left is the upper left part of the mask, enlarged, and that also goes
//! into the mask the next frame starts from. Nobody writes the pair that is read, but for a picture that stands still, which gets that last one.
//!
//! For its FidelityFX upscaler the engine has what is missing (title+0x28f0d50): the mask once more at the size drawn, brought from there into the
//! pair that is read, and then the same copy for the next frame the other one ends with (title+0x28f1360). With the settings of Series X the engine's
//! own upscaler shows as many pixels as are drawn, two thirds of the output's sides, and another pass enlarges that; there the mask is right. The
//! sizes differ with the settings of Series S (`LARP_CONSOLE=series-s`) and no other upscaler, where the console would have taken FidelityFX, with
//! `LARP_PC_SCALE` below two thirds, and for outputs wider than 6144.
//!
//! The question is the engine's own (title+0x575a620), the one by which it binds the other pair, so the two always agree. Without a mask, or with
//! equal sizes, the copy is called as before.
//!
//! After EngineHook (`dfd0ad8`, `crates/enginehook-adapter/src/output_size`, GPL-3.0-or-later), which calls the same function in this place and asks
//! its own setting for the scale.
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::title_code::{self, Site};

const SWITCH: &str = "LARP_TEMPORAL_MASK";

/// The last call of the upscaler's: `(record)`.
const CALL: usize = 0x28F_3B30;
const CALL_CODE: [u8; 5] = [0xE8, 0x2B, 0xD8, 0xFF, 0xFF];
/// What it calls: the mask into the one the next frame starts from. Nothing without a mask, or while the picture stands still.
const COPY: usize = 0x28F_1360;
const COPY_CODE: [u8; 16] = [0x48, 0x83, 0xEC, 0x28, 0x80, 0x79, 0x3E, 0x00, 0x75, 0x26, 0x80, 0x79, 0x60, 0x01, 0x75, 0x20];
/// The mask at the size drawn, from there into the pair that is read, and the copy. All of the function: a call and a jump.
const BRING: usize = 0x28F_0D50;
const BRING_CODE: [u8; 26] = [
    0x56, 0x48, 0x83, 0xEC, 0x20, 0x48, 0x89, 0xCE, 0xE8, 0x13, 0x00, 0x00, 0x00, 0x48, 0x89, 0xF1, 0x48, 0x83, 0xC4, 0x20, 0x5E, 0xE9, 0xF6, 0x05, 0x00, 0x00,
];
/// Where that call goes, as far as its look at the mask.
const RESOLVE: usize = 0x28F_0D70;
const RESOLVE_CODE: [u8; 27] = [
    0x41, 0x57, 0x41, 0x56, 0x56, 0x57, 0x55, 0x53, 0x48, 0x83, 0xEC, 0x58, 0x80, 0x3D, 0xEF, 0x63, 0x05, 0x04, 0x01, 0x75, 0x13, 0x80, 0x79, 0x60, 0x01, 0x74,
    0x0D,
];
/// Whether the size drawn and the upscaler's differ. All of the function: it compares four numbers.
const DIFFER: usize = 0x575_A620;
const DIFFER_CODE: [u8; 30] = [
    0x8B, 0x05, 0xD2, 0x46, 0x2A, 0x04, 0x8B, 0x0D, 0x30, 0x1F, 0x88, 0x03, 0x33, 0x05, 0x26, 0x1F, 0x88, 0x03, 0x33, 0x0D, 0xC4, 0x46, 0x2A, 0x04, 0x09, 0xC1,
    0x0F, 0x95, 0xC0, 0xC3,
];

const SITES: [&Site; 5] = [
    &Site { at: CALL, bytes: &CALL_CODE },
    &Site { at: COPY, bytes: &COPY_CODE },
    &Site { at: BRING, bytes: &BRING_CODE },
    &Site { at: RESOLVE, bytes: &RESOLVE_CODE },
    &Site { at: DIFFER, bytes: &DIFFER_CODE },
];

/// The byte of the record that says whether there is a mask.
const MASKED: usize = 0x60;

static BASE: AtomicUsize = AtomicUsize::new(0);
static SAID: AtomicBool = AtomicBool::new(false);

/// In the place of the copy: `(record)`.
extern "system" fn ends(record: usize) {
    let base = BASE.load(Ordering::Acquire);
    // SAFETY: the record is the title's own, which each of its two functions reads the same byte of. The three are the title's, compared before the
    // call was made to come here; the question takes nothing and changes nothing.
    unsafe {
        let differ: extern "system" fn() -> bool = std::mem::transmute(base + DIFFER);
        let bring = crate::title::get::<u8>(record + MASKED) == 1 && differ();
        if bring && !SAID.swap(true, Ordering::Relaxed) {
            tracing::info!("the engine: the mask of Focus mode is brought to the size of the picture ({SWITCH})");
        }
        let end: extern "system" fn(usize) = std::mem::transmute(base + if bring { BRING } else { COPY });
        end(record);
    }
}

/// Call before the game runs.
pub(super) fn install(base: usize) {
    title_code::guard(
        SWITCH,
        "the mask of Focus mode under the game's own upscaler",
        "Focus mode marks nothing, or the wrong places, where that draws less than it shows",
        // SAFETY: the mapped program of the build, before any thread of the game runs.
        || unsafe { place(base) },
    );
}

/// # Safety
/// `base` is the mapped program of the build, of which nothing runs yet; the bytes at the sites are compared.
unsafe fn place(base: usize) -> Result<(), String> {
    // SAFETY: by contract.
    unsafe { title_code::compare(base, &SITES) }?;
    BASE.store(base, Ordering::Release);
    // SAFETY: a direct call in mapped code whose bytes were just compared; the function has the signature of the one called there and is never freed.
    unsafe { larp_loader::call_site(base + CALL, &CALL_CODE, ends as *const () as usize) }.map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::super::title_code::image::Image;
    use super::*;

    /// The size drawn and the upscaler's, which the title keeps width and height of.
    const DRAWN: usize = 0x99F_ECF8;
    const SHOWN: usize = 0x8FD_C558;

    fn goes_to(at: usize, code: &[u8]) -> usize {
        (at + 5).wrapping_add_signed(i32::from_le_bytes(code[1..5].try_into().unwrap()) as isize)
    }

    fn reads(at: usize, code: &[u8]) -> usize {
        (at + 6).wrapping_add_signed(i32::from_le_bytes(code[2..6].try_into().unwrap()) as isize)
    }

    #[test]
    fn the_functions_are_those_the_title_s_code_names() {
        assert_eq!(goes_to(CALL, &CALL_CODE), COPY);
        assert_eq!(goes_to(BRING + 8, &BRING_CODE[8..]), RESOLVE);
        assert_eq!(goes_to(BRING + 21, &BRING_CODE[21..]), COPY, "it ends as the call did");
        assert_eq!([0, 6, 12, 18].map(|n| reads(DIFFER + n, &DIFFER_CODE[n..])), [DRAWN, SHOWN + 4, SHOWN, DRAWN + 4]);
        for (code, at) in [(&COPY_CODE[..], 10), (&RESOLVE_CODE[..], 21)] {
            assert_eq!(code[at..at + 4], [0x80, 0x79, MASKED as u8, 1], "both look at the same byte");
        }
    }

    #[test]
    fn other_code_is_left_alone() {
        Image::new(&SITES).refuses_other_code(&SITES, place);
    }

    /// The changed call itself, with the title's own question and two functions of the test's in the place of its other two.
    #[test]
    fn the_mask_is_brought_only_where_there_is_one_and_the_sizes_differ() {
        let image = Image::new(&SITES);
        // SAFETY: the test's own image.
        unsafe { place(image.base) }.unwrap();
        // `sub rsp, 28h` and `add rsp, 28h; ret` around the call.
        image.write(CALL - 4, &[0x48, 0x83, 0xEC, 0x28]);
        image.write(CALL + 5, &[0x48, 0x83, 0xC4, 0x28, 0xC3]);
        // `mov byte [rcx], n; ret`
        image.write(COPY, &[0xC6, 0x01, 1, 0xC3]);
        image.write(BRING, &[0xC6, 0x01, 2, 0xC3]);
        // SAFETY: the few instructions around the call.
        let upscaler: extern "system" fn(usize) = unsafe { std::mem::transmute(image.base + CALL - 4) };
        let ended = |drawn: [u32; 2], shown: [u32; 2], masked: u8| {
            for (at, [w, h]) in [(DRAWN, drawn), (SHOWN, shown)] {
                image.write(at, &[w.to_le_bytes(), h.to_le_bytes()].concat());
            }
            let mut record = [0u8; 0xB0];
            record[MASKED] = masked;
            upscaler(record.as_mut_ptr() as usize);
            record[0]
        };
        // Series X: two thirds of the output are drawn and "shown", which another pass enlarges.
        assert_eq!(ended([1706, 960], [1706, 960], 1), 1);
        // Series S: the upscaler has the size of the output.
        assert_eq!(ended([1280, 720], [1920, 1080], 1), 2);
        assert_eq!(ended([1280, 720], [1920, 1080], 0), 1, "no mask");
        assert_eq!(ended([1920, 720], [1920, 1080], 1), 2, "one side alone");
        assert_eq!(ended([1920, 1080], [1920, 1080], 1), 1);
    }

    #[test]
    #[ignore = "needs the game's program (TEQUILA_TEST_PROGRAM)"]
    fn the_game_s_program_has_this_code_and_only_the_call_changes() {
        let laid = super::super::program_tests::lay_out();
        // SAFETY: the program of this build, of which nothing runs; the places lie in it.
        unsafe {
            larp_loader::taken_for_own_program();
            let read = |at: usize, len: usize| std::slice::from_raw_parts((laid.base + at) as *const u8, len).to_vec();
            let around = |at: usize| (read(at - 16, 16), read(at + 5, 16));
            let before = around(CALL);
            place(laid.base).unwrap();
            assert_eq!(around(CALL), before);
            assert_eq!(read(CALL, 1), [0xE8]);
            assert_ne!(read(CALL, 5), CALL_CODE);
            for site in &SITES[1..] {
                assert_eq!(read(site.at, site.bytes.len()), site.bytes, "+{:#x}", site.at);
            }
            assert!(place(laid.base).is_err(), "it goes in once");
        }
    }
}

/// The game's own programs on this PC's card: what is left of a mask without the change, and with it. (`TEQUILA_TEST_PACK`; `TEQUILA_TEST_OUT=<folder>`
/// gets the pictures.)
#[cfg(test)]
mod replay {
    use windows::Win32::Graphics::Direct3D::ID3DBlob;
    use windows::Win32::Graphics::Direct3D12::*;
    use windows::Win32::Graphics::Dxgi::Common::*;

    use crate::render::desc::Stage;
    use crate::render::pack::{Pack, tests::real};
    use crate::render::testgpu::{Gpu, committed};

    /// Both of the upscaler's own programs, and the one for the mask alone.
    const UPSCALERS: [u64; 2] = [0x22F4_9712_93B8_FDCC, 0xDF11_DCD0_12CD_7382];
    const ALONE: u64 = 0xDFD9_21DE_B14C_6503;
    const DRAWN: [u32; 2] = [1280, 720];
    const SHOWN: [u32; 2] = [1920, 1080];

    fn root(device: &ID3D12Device) -> ID3D12RootSignature {
        let range = |kind, count, at| D3D12_DESCRIPTOR_RANGE {
            RangeType: kind,
            NumDescriptors: count,
            BaseShaderRegister: 0,
            RegisterSpace: 2,
            OffsetInDescriptorsFromTableStart: at,
        };
        let ranges = [range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, 15, 0), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, 6, 15)];
        let named = |kind, register| D3D12_ROOT_PARAMETER {
            ParameterType: kind,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: register, RegisterSpace: 1 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        };
        let parameters = [
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS,
                Anonymous: D3D12_ROOT_PARAMETER_0 { Constants: D3D12_ROOT_CONSTANTS { ShaderRegister: 0, RegisterSpace: 0, Num32BitValues: 8 } },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
            named(D3D12_ROOT_PARAMETER_TYPE_CBV, 128),
            named(D3D12_ROOT_PARAMETER_TYPE_CBV, 129),
            named(D3D12_ROOT_PARAMETER_TYPE_SRV, 128),
            named(D3D12_ROOT_PARAMETER_TYPE_SRV, 129),
            named(D3D12_ROOT_PARAMETER_TYPE_SRV, 130),
            D3D12_ROOT_PARAMETER {
                ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
                Anonymous: D3D12_ROOT_PARAMETER_0 {
                    DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 2, pDescriptorRanges: ranges.as_ptr() },
                },
                ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            },
        ];
        let sampler = |register| D3D12_STATIC_SAMPLER_DESC {
            Filter: D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT,
            AddressU: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressV: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            AddressW: D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
            MaxLOD: f32::MAX,
            ShaderRegister: register,
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
            ..Default::default()
        };
        let samplers = [sampler(0), sampler(1)];
        let desc = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: parameters.len() as u32,
            pParameters: parameters.as_ptr(),
            NumStaticSamplers: 2,
            pStaticSamplers: samplers.as_ptr(),
            Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
        };
        // SAFETY: what the description names lives through the call.
        unsafe {
            let mut blob: Option<ID3DBlob> = None;
            D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None).unwrap();
            let blob = blob.unwrap();
            device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize())).unwrap()
        }
    }

    fn texture(device: &ID3D12Device, format: DXGI_FORMAT, [w, h]: [u32; 2]) -> ID3D12Resource {
        let desc = D3D12_RESOURCE_DESC {
            Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            Width: w.into(),
            Height: h,
            DepthOrArraySize: 1,
            MipLevels: 1,
            Format: format,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS | D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS,
            ..Default::default()
        };
        let mut made: Option<ID3D12Resource> = None;
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        // SAFETY: a plain creation (its memory is nought).
        unsafe { device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, D3D12_RESOURCE_STATE_COMMON, None, &mut made) }.unwrap();
        made.unwrap()
    }

    /// What a program reads and writes: `mask` as its texture `at`, those in `words` hold whole numbers, and all but the mask is nought.
    struct Run<'a> {
        code: &'a [u8],
        at: usize,
        words: &'a [usize],
        mask: &'a ID3D12Resource,
        into: &'a ID3D12Resource,
        groups: [u32; 2],
    }

    fn run(gpu: &Gpu, root: &ID3D12RootSignature, [constants, nought]: [&ID3D12Resource; 2], r: Run<'_>) {
        let Run { code, at, words, mask, into, groups } = r;
        // SAFETY: objects of the test's own, which live until the list has run.
        unsafe {
            let heap: ID3D12DescriptorHeap = gpu
                .device
                .CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                    Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                    NumDescriptors: 21,
                    Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                    NodeMask: 0,
                })
                .unwrap();
            let step = gpu.device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let place = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: heap.GetCPUDescriptorHandleForHeapStart().ptr + i * step };
            for i in 0..15 {
                let format = if i == at { DXGI_FORMAT_R8G8B8A8_UNORM } else if words.contains(&i) { DXGI_FORMAT_R32_UINT } else { DXGI_FORMAT_R32_FLOAT };
                let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_TEXTURE2D,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Texture2D: D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() } },
                };
                gpu.device.CreateShaderResourceView((i == at).then_some(mask), Some(&view), place(i));
            }
            for i in 0..6 {
                let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: if i == 0 { DXGI_FORMAT_R8G8B8A8_UNORM } else { DXGI_FORMAT_R32_FLOAT },
                    ViewDimension: D3D12_UAV_DIMENSION_TEXTURE2D,
                    ..Default::default()
                };
                gpu.device.CreateUnorderedAccessView((i == 0).then_some(into), None, Some(&view), place(15 + i));
            }
            let pipeline: ID3D12PipelineState = gpu
                .device
                .CreateComputePipelineState(&D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: std::mem::transmute_copy(root),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                })
                .unwrap();
            gpu.run(|l| {
                l.SetDescriptorHeaps(&[Some(heap.clone())]);
                l.SetComputeRootSignature(root);
                l.SetPipelineState(&pipeline);
                l.SetComputeRoot32BitConstants(0, 8, [0u32; 8].as_ptr().cast(), 0);
                l.SetComputeRootConstantBufferView(1, constants.GetGPUVirtualAddress());
                l.SetComputeRootConstantBufferView(2, nought.GetGPUVirtualAddress());
                for i in 3..6 {
                    l.SetComputeRootShaderResourceView(i, nought.GetGPUVirtualAddress());
                }
                l.SetComputeRootDescriptorTable(6, heap.GetGPUDescriptorHandleForHeapStart());
                l.Dispatch(groups[0], groups[1], 1);
            });
        }
    }

    fn read(gpu: &Gpu, from: &ID3D12Resource, [w, h]: [u32; 2]) -> Vec<u8> {
        let pitch = (w * 4).next_multiple_of(256);
        let rows = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * h), D3D12_RESOURCE_FLAG_NONE);
        gpu.copy_rows(from, &rows, DXGI_FORMAT_R8G8B8A8_UNORM, [w, h], pitch, false);
        gpu.read_buffer(&rows, 0, u64::from(pitch * h)).chunks(pitch as usize).flat_map(|row| row[..w as usize * 4].to_vec()).collect()
    }

    fn save(name: &str, pixels: &[u8], [w, h]: [u32; 2]) {
        let Some(folder) = std::env::var_os("TEQUILA_TEST_OUT") else { return };
        let mut file = format!("P6 {w} {h} 255\n").into_bytes();
        file.extend(pixels.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
        std::fs::write(std::path::Path::new(&folder).join(name), file).unwrap();
    }

    #[test]
    #[ignore = "needs the pack (TEQUILA_TEST_PACK) and a card"]
    fn the_upscaler_s_own_program_leaves_a_part_of_the_mask_and_the_other_one_all_of_it() {
        let gpu = Gpu::get().expect("a card");
        let pack = Pack::open(&real()).unwrap();
        let root = root(&gpu.device);
        // Three people: a head and a body each, in a channel of their own.
        let [w, h] = DRAWN;
        let mut painted = vec![0u8; (w * h * 4) as usize];
        for (n, (cx, size)) in [(300.0f32, 180.0f32), (700.0, 120.0), (1080.0, 230.0)].into_iter().enumerate() {
            for y in 0..h {
                for x in 0..w {
                    let (dx, dy) = ((x as f32 - cx) / size, (y as f32 - 400.0) / size);
                    let (head, body) = (dx.hypot(dy + 1.0) < 0.3, dx.abs() < 0.45 && (-0.65..1.1).contains(&dy));
                    if head || body {
                        painted[((y * w + x) * 4) as usize + n] = 255;
                    }
                }
            }
        }
        let mask = texture(&gpu.device, DXGI_FORMAT_R8G8B8A8_UNORM, DRAWN);
        let pitch = (w * 4).next_multiple_of(256);
        let rows = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, u64::from(pitch * h), D3D12_RESOURCE_FLAG_NONE);
        let padded: Vec<u8> = painted.chunks((w * 4) as usize).flat_map(|row| [row, &vec![0; (pitch - w * 4) as usize]].concat()).collect();
        gpu.write_buffer(&rows, 0, &padded);
        gpu.copy_rows(&mask, &rows, DXGI_FORMAT_R8G8B8A8_UNORM, DRAWN, pitch, true);

        let nought = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&nought, 0, &vec![0; 1 << 16]);
        // As title+0x28f1ea0 fills them: the two sizes, a mask, and nothing to go by from the frame before.
        let size = |[w, h]: [u32; 2]| [w as f32, h as f32, 1.0 / w as f32, 1.0 / h as f32].map(f32::to_bits);
        let mut words = [0u32; 64];
        words[..4].copy_from_slice(&size(DRAWN));
        words[8..12].copy_from_slice(&size(SHOWN));
        words[0x48 / 4] = 1;
        words[0x4C / 4] = u32::MAX;
        words[0x50 / 4] = u32::MAX;
        let constants = committed(&gpu.device, D3D12_HEAP_TYPE_DEFAULT, 1 << 16, D3D12_RESOURCE_FLAG_NONE);
        gpu.write_buffer(&constants, 0, &words.iter().flat_map(|w| w.to_le_bytes()).collect::<Vec<_>>());

        save("mask_drawn.ppm", &painted, DRAWN);
        let differ = |a: &[u8], b: &[u8]| a.chunks(4).zip(b.chunks(4)).filter(|(a, b)| a != b).count();
        let marked = painted.chunks(4).filter(|p| **p != [0; 4]).count();
        for hash in UPSCALERS {
            // The pair the engine binds where the sizes differ is as large as what is drawn.
            let other = texture(&gpu.device, DXGI_FORMAT_R8G8B8A8_UNORM, DRAWN);
            let code = pack.program(hash, Stage::Compute).unwrap().code;
            let groups = SHOWN.map(|n| n.div_ceil(8));
            run(&gpu, &root, [&constants, &nought], Run { code: &code, at: 3, words: &[5, 7, 8, 11], mask: &mask, into: &other, groups });
            let without = read(&gpu, &other, DRAWN);
            save(&format!("mask_without_{hash:016x}.ppm"), &without, DRAWN);
            // It is the mask at the pixels of the larger picture, as far as those go.
            let at = |pixels: &[u8], x: u32, y: u32| pixels[((y * w + x) * 4) as usize..][..4].to_vec();
            let inside = (0..h).flat_map(|y| (0..w).map(move |x| (x, y)));
            let enlarged = inside.filter(|&(x, y)| at(&without, x, y) == at(&painted, (x * 2 + 1) / 3, (y * 2 + 1) / 3)).count();
            let wrong = differ(&without, &painted);
            println!("{hash:016x}: {wrong} of {} pixels of the mask are wrong ({marked} are marked); {enlarged} are those of the mask enlarged by 1.5", w * h);
            assert!(wrong > marked / 2, "{wrong}");
            assert!(enlarged > (w * h) as usize * 98 / 100, "{enlarged}");
            // Then as title+0x28f0d50 does.
            let code = pack.program(ALONE, Stage::Compute).unwrap().code;
            let groups = DRAWN.map(|n| n.div_ceil(16));
            run(&gpu, &root, [&constants, &nought], Run { code: &code, at: 2, words: &[3, 4, 5], mask: &mask, into: &other, groups });
            let with = read(&gpu, &other, DRAWN);
            save(&format!("mask_with_{hash:016x}.ppm"), &with, DRAWN);
            println!("{hash:016x}: and {} with the change", differ(&with, &painted));
            assert_eq!(differ(&with, &painted), 0);
        }
        assert!(gpu.complaints().is_empty(), "{:?}", gpu.complaints());
    }
}
