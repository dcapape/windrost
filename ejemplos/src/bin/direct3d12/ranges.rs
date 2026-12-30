//! What the shaders of `ranges.hlsl`, for the model 5.1, receive: a table with a range for each
//! thing, in the registers and spaces said there.

use super::gpu::{Gpu, buffer, create, transition};
use super::{COLORS, COUNT, Result};
use std::mem::ManuallyDrop;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

/// The color of each corner, as in `shaders.hlsl`.
const TINTS: [[f32; 4]; 3] = [
    [1.0, 0.0, 0.0, 1.0],
    [0.0, 1.0, 0.0, 1.0],
    [0.0, 0.0, 1.0, 1.0],
];
const PICTURES: usize = 4;
/// The picture and the sampler that are used.
const CHOSEN: [u32; 2] = [2, 1];
/// What is added to each square is the last one, of two rows of four.
const ADDED: [u32; 8] = [1000, 1001, 1002, 1003, 1004, 1005, 1006, 7];
/// In how many pieces the results are given.
const PARTS: usize = 4;

/// Where each thing is in the memory that the card reads. Pictures go every 512 bytes and
/// constants every 256.
const PICTURE_STEP: usize = 512;
const TINT_STEP: usize = 256;
/// What a row of constants takes.
const ROW: usize = size_of::<[u32; 4]>();
const TINTS_AT: usize = PICTURES * PICTURE_STEP;
const CHOSEN_AT: usize = TINTS_AT + TINTS.len() * TINT_STEP;
const ADDED_AT: usize = CHOSEN_AT + ROW;
const SIZE: usize = ADDED_AT + size_of::<[u32; 8]>();

pub struct Ranges {
    /// What the shaders receive, to draw and to calculate.
    pub roots: [ID3D12RootSignature; 2],
    /// Where the results are left.
    pub values: ID3D12Resource,
    table: ID3D12DescriptorHeap,
    samplers: ID3D12DescriptorHeap,
    /// The card reads them while it draws.
    _read: Vec<ID3D12Resource>,
}

impl Ranges {
    /// The signatures come in `signed`: a shader that says its own, and one compiled alone.
    pub unsafe fn new(gpu: &mut Gpu, signed: [&[u8]; 2]) -> Result<Self> {
        // SAFETY: everything outlives what the card does, which is waited for.
        unsafe {
            let given = create(
                &gpu.device,
                D3D12_HEAP_TYPE_UPLOAD,
                &buffer(SIZE as u64, D3D12_RESOURCE_FLAG_NONE),
                D3D12_RESOURCE_STATE_GENERIC_READ,
            )?;
            fill(&given)?;
            let mut read = Vec::new();
            for number in 0..PICTURES {
                read.push(picture(gpu, &given, number)?);
            }
            gpu.run()?;
            let size = COUNT * size_of::<u32>();
            let values = create(
                &gpu.device,
                D3D12_HEAP_TYPE_DEFAULT,
                &buffer(size as u64, D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS),
                D3D12_RESOURCE_STATE_COMMON,
            )?;
            let table = table(gpu, &given, &read, &values)?;
            read.push(given);
            Ok(Self {
                roots: [
                    gpu.device.CreateRootSignature(0, signed[0])?,
                    gpu.device.CreateRootSignature(0, signed[1])?,
                ],
                values,
                table,
                samplers: samplers(gpu)?,
                _read: read,
            })
        }
    }

    unsafe fn heaps(&self, list: &ID3D12GraphicsCommandList) -> [D3D12_GPU_DESCRIPTOR_HANDLE; 2] {
        let heaps = [&self.table, &self.samplers];
        // SAFETY: the heaps outlive what the card does.
        unsafe {
            list.SetDescriptorHeaps(&heaps.map(|heap| Some(heap.clone())));
            heaps.map(|heap| heap.GetGPUDescriptorHandleForHeapStart())
        }
    }

    /// After choosing the signature.
    pub unsafe fn give_to_draw(&self, list: &ID3D12GraphicsCommandList) {
        // SAFETY: the parameters are those of `ROOT`, in `ranges.hlsl`.
        unsafe {
            let [table, samplers] = self.heaps(list);
            list.SetGraphicsRootDescriptorTable(1, table);
            list.SetGraphicsRootDescriptorTable(2, samplers);
        }
    }

    /// After choosing the signature.
    pub unsafe fn give_to_calculate(&self, list: &ID3D12GraphicsCommandList) {
        // SAFETY: the parameters are those of `ROOT`, in `ranges.hlsl`.
        unsafe {
            let [table, samplers] = self.heaps(list);
            list.SetComputeRootDescriptorTable(1, table);
            list.SetComputeRootDescriptorTable(2, samplers);
        }
    }
}

/// What does not change: the pictures, of two pixels, the colors and the numbers.
unsafe fn fill(given: &ID3D12Resource) -> Result {
    let mut data = std::ptr::null_mut();
    // SAFETY: there is room for `SIZE`, and everything goes inside.
    unsafe {
        given.Map(0, None, Some(&mut data))?;
        let data = std::slice::from_raw_parts_mut(data.cast::<u8>(), SIZE);
        data.fill(0);
        data[CHOSEN[0] as usize * PICTURE_STEP..][..4].fill(0xFF);
        let mut put = |at: usize, words: &[u32]| {
            for (word, place) in words.iter().zip(data[at..].as_chunks_mut().0) {
                *place = word.to_le_bytes();
            }
        };
        for (number, tint) in TINTS.iter().enumerate() {
            put(TINTS_AT + number * TINT_STEP, &tint.map(f32::to_bits));
        }
        put(CHOSEN_AT, &CHOSEN);
        put(ADDED_AT, &ADDED);
        given.Unmap(0, None);
    }
    Ok(())
}

unsafe fn picture(gpu: &Gpu, given: &ID3D12Resource, number: usize) -> Result<ID3D12Resource> {
    let description = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_TEXTURE2D,
        Width: 2,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        Format: COLORS,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        ..Default::default()
    };
    // SAFETY: the caller waits for the card before releasing them.
    unsafe {
        let made = create(
            &gpu.device,
            D3D12_HEAP_TYPE_DEFAULT,
            &description,
            D3D12_RESOURCE_STATE_COPY_DEST,
        )?;
        let mut to = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(made.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX,
            ..Default::default()
        };
        let mut from = D3D12_TEXTURE_COPY_LOCATION {
            pResource: ManuallyDrop::new(Some(given.clone())),
            Type: D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT,
            Anonymous: D3D12_TEXTURE_COPY_LOCATION_0 {
                PlacedFootprint: D3D12_PLACED_SUBRESOURCE_FOOTPRINT {
                    Offset: (number * PICTURE_STEP) as u64,
                    Footprint: D3D12_SUBRESOURCE_FOOTPRINT {
                        Format: COLORS,
                        Width: 2,
                        Height: 1,
                        Depth: 1,
                        RowPitch: D3D12_TEXTURE_DATA_PITCH_ALIGNMENT,
                    },
                },
            },
        };
        gpu.list.CopyTextureRegion(&to, 0, 0, 0, &from, None);
        ManuallyDrop::drop(&mut to.pResource);
        ManuallyDrop::drop(&mut from.pResource);
        transition(
            &gpu.list,
            &made,
            D3D12_RESOURCE_STATE_COPY_DEST,
            D3D12_RESOURCE_STATE_PIXEL_SHADER_RESOURCE,
        );
        Ok(made)
    }
}

/// A heap that the shaders see, and where each of its places is.
unsafe fn heap(
    gpu: &Gpu,
    kind: D3D12_DESCRIPTOR_HEAP_TYPE,
    count: usize,
) -> Result<(
    ID3D12DescriptorHeap,
    impl Iterator<Item = D3D12_CPU_DESCRIPTOR_HANDLE> + use<>,
)> {
    let description = D3D12_DESCRIPTOR_HEAP_DESC {
        Type: kind,
        NumDescriptors: count as u32,
        Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
        ..Default::default()
    };
    // SAFETY: the description outlives the call.
    unsafe {
        let heap: ID3D12DescriptorHeap = gpu.device.CreateDescriptorHeap(&description)?;
        let first = heap.GetCPUDescriptorHandleForHeapStart();
        let step = gpu.device.GetDescriptorHandleIncrementSize(kind) as usize;
        let places = (0..count).map(move |at| D3D12_CPU_DESCRIPTOR_HANDLE {
            ptr: first.ptr + at * step,
        });
        Ok((heap, places))
    }
}

/// In the order of the ranges.
unsafe fn table(
    gpu: &Gpu,
    given: &ID3D12Resource,
    pictures: &[ID3D12Resource],
    values: &ID3D12Resource,
) -> Result<ID3D12DescriptorHeap> {
    const WORD: usize = size_of::<u32>();
    let device = &gpu.device;
    let count = TINTS.len() + PICTURES + 2 + PARTS;
    // SAFETY: there are as many places as things, and what is pointed to outlives each call.
    unsafe {
        let (heap, mut places) = heap(gpu, D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV, count)?;
        let mut place = || places.next().ok_or("no hay sitio en la tabla");
        for number in 0..TINTS.len() {
            let view = D3D12_CONSTANT_BUFFER_VIEW_DESC {
                BufferLocation: given.GetGPUVirtualAddress()
                    + (TINTS_AT + number * TINT_STEP) as u64,
                SizeInBytes: TINT_STEP as u32,
            };
            device.CreateConstantBufferView(Some(&view), place()?);
        }
        for picture in pictures {
            device.CreateShaderResourceView(picture, None, place()?);
        }
        // One has a number in each place, and the other, which is read as constants, a row.
        for (at, size, format, stride) in [
            (CHOSEN_AT, WORD, DXGI_FORMAT_UNKNOWN, WORD as u32),
            (ADDED_AT, ROW, DXGI_FORMAT_R32G32B32A32_UINT, 0),
        ] {
            let view = D3D12_SHADER_RESOURCE_VIEW_DESC {
                Format: format,
                ViewDimension: D3D12_SRV_DIMENSION_BUFFER,
                Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING,
                Anonymous: D3D12_SHADER_RESOURCE_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_SRV {
                        FirstElement: (at / size) as u64,
                        NumElements: 2,
                        StructureByteStride: stride,
                        ..Default::default()
                    },
                },
                ..Default::default()
            };
            device.CreateShaderResourceView(given, Some(&view), place()?);
        }
        for part in 0..PARTS {
            let view = D3D12_UNORDERED_ACCESS_VIEW_DESC {
                ViewDimension: D3D12_UAV_DIMENSION_BUFFER,
                Anonymous: D3D12_UNORDERED_ACCESS_VIEW_DESC_0 {
                    Buffer: D3D12_BUFFER_UAV {
                        FirstElement: (part * COUNT / PARTS) as u64,
                        NumElements: (COUNT / PARTS) as u32,
                        StructureByteStride: WORD as u32,
                        ..Default::default()
                    },
                },
                ..Default::default()
            };
            device.CreateUnorderedAccessView(values, None, Some(&view), place()?);
        }
        Ok(heap)
    }
}

/// The first one does not repeat the picture.
unsafe fn samplers(gpu: &Gpu) -> Result<ID3D12DescriptorHeap> {
    let modes = [
        D3D12_TEXTURE_ADDRESS_MODE_CLAMP,
        D3D12_TEXTURE_ADDRESS_MODE_WRAP,
    ];
    // SAFETY: there are as many places as samplers, and each description outlives its call.
    unsafe {
        let (heap, places) = heap(gpu, D3D12_DESCRIPTOR_HEAP_TYPE_SAMPLER, modes.len())?;
        for (mode, place) in modes.into_iter().zip(places) {
            let description = D3D12_SAMPLER_DESC {
                Filter: D3D12_FILTER_MIN_MAG_MIP_POINT,
                AddressU: mode,
                AddressV: mode,
                AddressW: mode,
                ..Default::default()
            };
            gpu.device.CreateSampler(&description, place);
        }
        Ok(heap)
    }
}
