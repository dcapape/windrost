//! The card: what is asked of it, and waiting for it to do it.

use super::Result;
use std::mem::ManuallyDrop;
use std::{ptr, slice};
use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0};
use windows::Win32::Graphics::Direct3D::{
    D3D_FEATURE_LEVEL, D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_11_1, D3D_FEATURE_LEVEL_12_0,
    D3D_FEATURE_LEVEL_12_1, D3D_FEATURE_LEVEL_12_2, ID3DBlob,
};
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_SAMPLE_DESC;
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory2, DXGI_CREATE_FACTORY_FLAGS, IDXGIFactory4,
};
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::core::Interface;

pub struct Gpu {
    pub factory: IDXGIFactory4,
    pub device: ID3D12Device,
    pub queue: ID3D12CommandQueue,
    pub list: ID3D12GraphicsCommandList,
    allocator: ID3D12CommandAllocator,
    fence: ID3D12Fence,
    event: HANDLE,
    done: u64,
}

impl Gpu {
    pub unsafe fn new(level: D3D_FEATURE_LEVEL) -> Result<Self> {
        const DIRECT: D3D12_COMMAND_LIST_TYPE = D3D12_COMMAND_LIST_TYPE_DIRECT;
        // SAFETY: what is received outlives each call.
        unsafe {
            let factory: IDXGIFactory4 = CreateDXGIFactory2(DXGI_CREATE_FACTORY_FLAGS(0))?;
            let adapter = factory.EnumAdapters1(0)?;
            let mut device: Option<ID3D12Device> = None;
            D3D12CreateDevice(&adapter, level, &mut device)?;
            let device = device.ok_or("no hay tarjeta")?;
            let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC {
                Type: DIRECT,
                ..Default::default()
            })?;
            let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(DIRECT)?;
            Ok(Self {
                queue,
                list: device.CreateCommandList(0, DIRECT, &allocator, None)?,
                fence: device.CreateFence(0, D3D12_FENCE_FLAG_NONE)?,
                event: CreateEventW(None, false, false, None)?,
                done: 0,
                factory,
                device,
                allocator,
            })
        }
    }

    pub unsafe fn highest_level(&self) -> Result<D3D_FEATURE_LEVEL> {
        let levels = [
            D3D_FEATURE_LEVEL_11_0,
            D3D_FEATURE_LEVEL_11_1,
            D3D_FEATURE_LEVEL_12_0,
            D3D_FEATURE_LEVEL_12_1,
            D3D_FEATURE_LEVEL_12_2,
        ];
        let mut answer = D3D12_FEATURE_DATA_FEATURE_LEVELS {
            NumFeatureLevels: levels.len() as u32,
            pFeatureLevelsRequested: levels.as_ptr(),
            ..Default::default()
        };
        let size = size_of_val(&answer) as u32;
        // SAFETY: it is the structure of this question, and the levels outlive the call.
        unsafe {
            self.device.CheckFeatureSupport(
                D3D12_FEATURE_FEATURE_LEVELS,
                (&raw mut answer).cast(),
                size,
            )?;
        }
        Ok(answer.MaxSupportedFeatureLevel)
    }

    /// Does what has been asked for in the list, waits for it, and leaves it empty.
    pub unsafe fn run(&mut self) -> Result {
        const MOST: u32 = 60_000;
        // SAFETY: the list is not used while it is being done.
        unsafe {
            self.list.Close()?;
            self.queue.ExecuteCommandLists(&[Some(self.list.cast()?)]);
            self.done += 1;
            self.queue.Signal(&self.fence, self.done)?;
            if self.fence.GetCompletedValue() < self.done {
                self.fence.SetEventOnCompletion(self.done, self.event)?;
                if WaitForSingleObject(self.event, MOST) != WAIT_OBJECT_0 {
                    return Err("la tarjeta no termina".into());
                }
            }
            self.allocator.Reset()?;
            self.list.Reset(&self.allocator, None)?;
        }
        Ok(())
    }

    /// What the shaders receive.
    pub unsafe fn signature(
        &self,
        parameters: &[D3D12_ROOT_PARAMETER],
    ) -> Result<ID3D12RootSignature> {
        let description = D3D12_ROOT_SIGNATURE_DESC {
            NumParameters: parameters.len() as u32,
            pParameters: parameters.as_ptr(),
            ..Default::default()
        };
        let mut data = None;
        // SAFETY: the parameters outlive the call.
        unsafe {
            let version = D3D_ROOT_SIGNATURE_VERSION_1;
            D3D12SerializeRootSignature(&description, version, &mut data, None)?;
            let data = data.ok_or("no hay firma")?;
            Ok(self.device.CreateRootSignature(0, bytes(&data))?)
        }
    }

    /// Room for the views of the images that are drawn on.
    pub unsafe fn views(&self, count: u32) -> Result<ID3D12DescriptorHeap> {
        let description = D3D12_DESCRIPTOR_HEAP_DESC {
            Type: D3D12_DESCRIPTOR_HEAP_TYPE_RTV,
            NumDescriptors: count,
            ..Default::default()
        };
        // SAFETY: the description outlives the call.
        Ok(unsafe { self.device.CreateDescriptorHeap(&description)? })
    }
}

pub unsafe fn bytes(blob: &ID3DBlob) -> &[u8] {
    // SAFETY: the data lives as long as the object.
    unsafe { slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()) }
}

pub fn code(shader: &[u8]) -> D3D12_SHADER_BYTECODE {
    D3D12_SHADER_BYTECODE {
        pShaderBytecode: shader.as_ptr().cast(),
        BytecodeLength: shader.len(),
    }
}

pub fn buffer(size: u64, flags: D3D12_RESOURCE_FLAGS) -> D3D12_RESOURCE_DESC {
    D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        Flags: flags,
        ..Default::default()
    }
}

pub unsafe fn create(
    device: &ID3D12Device,
    heap: D3D12_HEAP_TYPE,
    description: &D3D12_RESOURCE_DESC,
    state: D3D12_RESOURCE_STATES,
) -> Result<ID3D12Resource> {
    let heap = D3D12_HEAP_PROPERTIES {
        Type: heap,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: what is pointed to outlives the call.
    unsafe {
        let flags = D3D12_HEAP_FLAG_NONE;
        device.CreateCommittedResource(&heap, flags, description, state, None, &mut made)?;
    }
    Ok(made.ok_or("no hay recurso")?)
}

/// Says that something is going to be used in another way.
pub unsafe fn transition(
    list: &ID3D12GraphicsCommandList,
    what: &ID3D12Resource,
    before: D3D12_RESOURCE_STATES,
    after: D3D12_RESOURCE_STATES,
) {
    let mut change = D3D12_RESOURCE_TRANSITION_BARRIER {
        pResource: ManuallyDrop::new(Some(what.clone())),
        Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
        StateBefore: before,
        StateAfter: after,
    };
    let barrier = D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            // SAFETY: only read during the call; the reference is released afterwards, once.
            Transition: ManuallyDrop::new(unsafe { ptr::read(&change) }),
        },
    };
    // SAFETY: the barrier outlives the call.
    unsafe {
        list.ResourceBarrier(&[barrier]);
        ManuallyDrop::drop(&mut change.pResource);
    }
}

/// What the card has left in a buffer.
pub unsafe fn contents<T: Copy>(from: &ID3D12Resource, count: usize) -> Result<Vec<T>> {
    let mut data = ptr::null_mut();
    // SAFETY: the caller guarantees that there is room for `count`.
    unsafe {
        from.Map(0, None, Some(&mut data))?;
        let copy = slice::from_raw_parts(data.cast::<T>(), count).to_vec();
        from.Unmap(0, None);
        Ok(copy)
    }
}
