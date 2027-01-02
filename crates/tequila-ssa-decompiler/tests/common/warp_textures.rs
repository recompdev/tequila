//! Textures, samplers and typed views for the software adapter. The processor
//! writes and reads them where they lie.

use super::{Buffer, Warp};
use crate::run::{Texture, size_at};
use tequila_ssa_decompiler::clean::{Border, Bound, Class, Clean, Filter, Fold, Resource, Sampler, Shape, Test, Wrap};
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// The sampler heap: the console's own, then those that programs hold.
const SAMPLERS: u32 = 2048;
const OWN: u32 = 1024;

/// The title's views of its networks' numbers.
pub fn halves_format(channels: u8) -> DXGI_FORMAT {
    match channels {
        1 => DXGI_FORMAT_R16_UINT,
        4 => DXGI_FORMAT_R16G16B16A16_UINT,
        _ => panic!("halves in {channels} channels"),
    }
}

pub fn format(whole: bool, channels: usize) -> DXGI_FORMAT {
    match (whole, channels) {
        (true, 1) => DXGI_FORMAT_R32_UINT,
        (true, 2) => DXGI_FORMAT_R32G32_UINT,
        (true, 3) => DXGI_FORMAT_R32G32B32_UINT,
        (true, _) => DXGI_FORMAT_R32G32B32A32_UINT,
        (false, 1) => DXGI_FORMAT_R32_FLOAT,
        (false, 2) => DXGI_FORMAT_R32G32_FLOAT,
        (false, 3) => DXGI_FORMAT_R32G32B32_FLOAT,
        (false, _) => DXGI_FORMAT_R32G32B32A32_FLOAT,
    }
}

/// Slices of an array, 1 for the rest.
fn slices(shape: Shape, size: [u32; 3]) -> u32 {
    if matches!(shape, Shape::Texture3D) { 1 } else { size[2] }
}

pub struct Picture {
    resource: ID3D12Resource,
    shape: Shape,
    format: DXGI_FORMAT,
}

impl Warp {
    pub fn picture(&self, r: &Resource, t: &Texture) -> Picture {
        let heap = D3D12_HEAP_PROPERTIES { Type: D3D12_HEAP_TYPE_DEFAULT, ..Default::default() };
        let written = if r.class == Class::Write { D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS } else { D3D12_RESOURCE_FLAG_NONE };
        let desc = D3D12_RESOURCE_DESC {
            Dimension: match r.shape {
                Shape::Texture1D { .. } => D3D12_RESOURCE_DIMENSION_TEXTURE1D,
                Shape::Texture3D => D3D12_RESOURCE_DIMENSION_TEXTURE3D,
                _ => D3D12_RESOURCE_DIMENSION_TEXTURE2D,
            },
            Width: t.size[0].into(),
            Height: t.size[1],
            DepthOrArraySize: t.size[2] as u16,
            MipLevels: t.levels.len() as u16,
            Format: format(t.whole, t.channels),
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            // It goes back to the common state by itself.
            Flags: D3D12_RESOURCE_FLAG_ALLOW_SIMULTANEOUS_ACCESS | written,
            ..Default::default()
        };
        let (state, mut resource) = (D3D12_RESOURCE_STATE_COMMON, None::<ID3D12Resource>);
        // SAFETY: a plain texture on a live device.
        let resource = unsafe {
            self.device.CreateCommittedResource(&heap, D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut resource).unwrap();
            resource.unwrap()
        };
        let picture = Picture { resource, shape: r.shape, format: desc.Format };
        for level in 0..t.levels.len() {
            self.level(&picture, &mut t.clone(), level, true);
        }
        picture
    }

    /// The first level, which is the one that is written.
    pub fn read(&self, picture: &Picture, t: &mut Texture) {
        self.level(picture, t, 0, false);
    }

    /// The words of a level to the texture, or back.
    fn level(&self, picture: &Picture, t: &mut Texture, level: usize, to_texture: bool) {
        let [width, height, depth] = size_at(picture.shape, t.size, level);
        let slices = slices(picture.shape, t.size);
        let row = width as usize * t.channels;
        // Rows of a copy start on 256 bytes and are here no longer; the slices
        // of a copy on 512.
        let pitch = 64;
        let layer = pitch * (height as usize).next_multiple_of(2);
        let place = |n: usize| n / row / height as usize * layer + n / row % height as usize * pitch + n % row;
        let mut held = vec![0; layer * depth as usize];
        for (n, word) in t.levels[level].iter().enumerate() {
            held[place(n)] = *word;
        }
        let held = Buffer::new(&self.device, &held, 0);
        self.work(|list| {
            for slice in 0..slices {
                let footprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: 4 * (slice as usize * layer) as u64,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: picture.format,
                        Width: width,
                        Height: height,
                        Depth: depth / slices,
                        RowPitch: 4 * pitch as u32,
                    },
                };
                let words = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: ManuallyDrop::new(Some(held.resource.clone())),
                    Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 { PlacedFootprint: footprint },
                };
                let part = D3D12_TEXTURE_COPY_LOCATION {
                    pResource: ManuallyDrop::new(Some(picture.resource.clone())),
                    Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
                    Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                        SubresourceIndex: level as u32 + slice * t.levels.len() as u32,
                    },
                };
                let (mut to, mut from) = if to_texture { (part, words) } else { (words, part) };
                // SAFETY: both places are inside live resources.
                unsafe {
                    list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
                    ManuallyDrop::drop(&mut to.pResource);
                    ManuallyDrop::drop(&mut from.pResource);
                }
            }
        });
        for (n, word) in t.levels[level].iter_mut().enumerate() {
            // SAFETY: mapped memory of the size of `held`, and the work is done.
            *word = unsafe { *held.data.add(place(n)) };
        }
    }

    pub fn picture_view(&self, heap: &ID3D12DescriptorHeap, slot: u32, class: Class, picture: &Picture, t: &Texture) {
        let at = self.slot(heap, slot);
        let (levels, count) = (t.levels.len() as u32, t.size[2]);
        let format = format(t.whole, t.channels);
        if class == Class::Write {
            use D3D12_UNORDERED_ACCESS_VIEW_DESC_0 as View;
            let (dimension, view) = match picture.shape {
                Shape::Texture1D { array: false } => (D3D12_UAV_DIMENSION_TEXTURE1D, View::default()),
                Shape::Texture1D { .. } => {
                    let array = D3D12_TEX1D_ARRAY_UAV { ArraySize: count, ..Default::default() };
                    (D3D12_UAV_DIMENSION_TEXTURE1DARRAY, View { Texture1DArray: array })
                }
                Shape::Texture2D { array: false, .. } => (D3D12_UAV_DIMENSION_TEXTURE2D, View::default()),
                Shape::Texture2D { .. } => {
                    let array = D3D12_TEX2D_ARRAY_UAV { ArraySize: count, ..Default::default() };
                    (D3D12_UAV_DIMENSION_TEXTURE2DARRAY, View { Texture2DArray: array })
                }
                Shape::Texture3D => {
                    let whole = D3D12_TEX3D_UAV { WSize: count, ..Default::default() };
                    (D3D12_UAV_DIMENSION_TEXTURE3D, View { Texture3D: whole })
                }
                other => panic!("a store to {other:?}"),
            };
            let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: format, ViewDimension: dimension, Anonymous: view };
            // SAFETY: the view is of the whole texture.
            unsafe { self.device.CreateUnorderedAccessView(&picture.resource, None, Some(&desc), at) };
            return;
        }
        use D3D12_SHADER_RESOURCE_VIEW_DESC_0 as View;
        let (dimension, view) = match picture.shape {
            Shape::Texture1D { array: false } => {
                let whole = D3D12_TEX1D_SRV { MipLevels: levels, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURE1D, View { Texture1D: whole })
            }
            Shape::Texture1D { .. } => {
                let array = D3D12_TEX1D_ARRAY_SRV { MipLevels: levels, ArraySize: count, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURE1DARRAY, View { Texture1DArray: array })
            }
            Shape::Texture2D { array: false, .. } => {
                let whole = D3D12_TEX2D_SRV { MipLevels: levels, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURE2D, View { Texture2D: whole })
            }
            Shape::Texture2D { .. } => {
                let array = D3D12_TEX2D_ARRAY_SRV { MipLevels: levels, ArraySize: count, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURE2DARRAY, View { Texture2DArray: array })
            }
            Shape::Texture3D => {
                let whole = D3D12_TEX3D_SRV { MipLevels: levels, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURE3D, View { Texture3D: whole })
            }
            Shape::Cube { array: false } => {
                let whole = D3D12_TEXCUBE_SRV { MipLevels: levels, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURECUBE, View { TextureCube: whole })
            }
            _ => {
                let array = D3D12_TEXCUBE_ARRAY_SRV { MipLevels: levels, NumCubes: count / 6, ..Default::default() };
                (D3D12_SRV_DIMENSION_TEXTURECUBEARRAY, View { TextureCubeArray: array })
            }
        };
        let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
            Format: format,
            ViewDimension: dimension,
            Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
            Anonymous: view,
        };
        // SAFETY: the view is of the whole texture.
        unsafe { self.device.CreateShaderResourceView(&picture.resource, Some(&desc), at) };
    }

    /// The view of a typed buffer.
    pub fn typed_view(&self, heap: &ID3D12DescriptorHeap, slot: u32, class: Class, format: DXGI_FORMAT, count: u32, buffer: &Buffer) {
        let at = self.slot(heap, slot);
        // SAFETY: the views are inside the buffer.
        unsafe {
            if class == Class::Write {
                let view = D3D12_BUFFER_UAV { NumElements: count, ..Default::default() };
                let desc = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                    Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 { Buffer: view },
                };
                self.device.CreateUnorderedAccessView(&buffer.resource, None, Some(&desc), at);
            } else {
                let view = D3D12_BUFFER_SRV { NumElements: count, ..Default::default() };
                let desc = D3D12_SHADER_RESOURCE_VIEW_DESC {
                    Format: format,
                    ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                    Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                    Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 { Buffer: view },
                };
                self.device.CreateShaderResourceView(&buffer.resource, Some(&desc), at);
            }
        }
    }

    /// The samplers `p` holds, each in its slot behind the console's and in the
    /// slot with the number of its resource.
    pub fn sampler_heap(&self, p: &Clean, own: &[Sampler]) -> ID3D12DescriptorHeap {
        let kind = D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER;
        let desc = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: kind,
            NumDescriptors: SAMPLERS,
            Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
            ..Default::default()
        };
        let numbered = p.resources.iter().zip(0..).filter_map(|(r, n)| match r.bound {
            Bound::Fixed(s) => Some((n, s)),
            _ => None,
        });
        // SAFETY: a live device, slots inside the heap.
        unsafe {
            let heap: ID3D12DescriptorHeap = self.device.CreateDescriptorHeap(&desc).unwrap();
            let step = self.device.GetDescriptorHandleIncrementSize(kind);
            let start = heap.GetCPUDescriptorHandleForHeapStart();
            for (slot, s) in numbered.chain((OWN..).zip(own.iter().copied())) {
                let at = D3D12_CPU_DESCRIPTOR_HANDLE { ptr: start.ptr + (slot * step) as usize };
                self.device.CreateSampler(&sampler(&s), at);
            }
            heap
        }
    }
}

fn sampler(s: &Sampler) -> D3D12_SAMPLER_DESC {
    let linear = |f: Filter| i32::from(f == Filter::Linear);
    // What a filter does with its texels: one of the four ways, so a minimum
    // compares nothing.
    let does = match s.fold {
        Fold::Average if s.test == Test::Never => 0,
        Fold::Average => 0x80,
        Fold::Minimum => 0x100,
        Fold::Maximum => 0x180,
    };
    let wrap = |w: Wrap| match w {
        Wrap::Wrap => D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        Wrap::Mirror => D3D12_TEXTURE_ADDRESS_MODE_MIRROR,
        Wrap::Clamp => D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        Wrap::MirrorOnce => D3D12_TEXTURE_ADDRESS_MODE_MIRROR_ONCE,
        Wrap::Border => D3D12_TEXTURE_ADDRESS_MODE_BORDER,
    };
    assert_eq!(s.border, Border::TransparentBlack);
    D3D12_SAMPLER_DESC {
        Filter: D3D12_FILTER(does | linear(s.min) << 4 | linear(s.mag) << 2 | linear(s.mip)),
        AddressU: wrap(s.wrap[0]),
        AddressV: wrap(s.wrap[1]),
        AddressW: wrap(s.wrap[2]),
        MipLODBias: f32::from(s.lod_bias) / 256.0,
        MaxAnisotropy: 1,
        ComparisonFunc: D3D12_COMPARISON_FUNC(s.test as i32 + 1),
        BorderColor: [0.0; 4],
        MinLOD: f32::from(s.least_lod) / 256.0,
        MaxLOD: f32::from(s.most_lod) / 256.0,
    }
}
