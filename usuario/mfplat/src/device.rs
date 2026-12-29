//! Sharing a Direct3D device, and the samples that are already made for it.

use crate::attributes;
use crate::buffers;
use crate::common::*;
use crate::pixels::{self, Format, Surface};
use crate::types::Image;
use std::collections::HashSet;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT, DXGI_SAMPLE_DESC};

#[derive(Default)]
struct State {
    device: Option<IUnknown>,
    /// The handles that are good, and those that were for the device before.
    open: HashSet<usize>,
    old: HashSet<usize>,
    next: usize,
    /// Which one has it, and how many times.
    owner: Option<usize>,
}

#[implement(IMFDXGIDeviceManager)]
struct Manager {
    token: u32,
    state: Mutex<State>,
    changed: Condvar,
}

impl State {
    fn check(&self, handle: HANDLE) -> Result<IUnknown> {
        let handle = handle.0 as usize;
        if self.old.contains(&handle) {
            return fail(MF_E_DXGI_NEW_VIDEO_DEVICE);
        }
        if !self.open.contains(&handle) {
            return fail(windows::Win32::Foundation::E_HANDLE);
        }
        self.device
            .clone()
            .ok_or(Error::from_hresult(MF_E_DXGI_DEVICE_NOT_INITIALIZED))
    }
}

impl IMFDXGIDeviceManager_Impl for Manager_Impl {
    fn CloseDeviceHandle(&self, handle: HANDLE) -> Result<()> {
        let mut state = lock(&self.state);
        let handle = handle.0 as usize;
        if state.owner == Some(handle) {
            state.owner = None;
            self.changed.notify_all();
        }
        let was_there = state.open.remove(&handle) || state.old.remove(&handle);
        if was_there {
            Ok(())
        } else {
            fail(windows::Win32::Foundation::E_HANDLE)
        }
    }
    fn GetVideoService(
        &self,
        handle: HANDLE,
        id: *const GUID,
        target: *mut *mut c_void,
    ) -> Result<()> {
        let device = lock(&self.state).check(handle)?;
        // SAFETY: the caller guarantees the pointers, here and in the others.
        unsafe { give_as(target, &device, id) }
    }
    fn LockDevice(
        &self,
        handle: HANDLE,
        id: *const GUID,
        target: *mut *mut c_void,
        waits: BOOL,
    ) -> Result<()> {
        let mut state = lock(&self.state);
        let device = loop {
            let device = state.check(handle)?;
            if state.owner.is_none_or(|owner| owner == handle.0 as usize) {
                break device;
            }
            if !waits.as_bool() {
                return fail(MF_E_DXGI_VIDEO_DEVICE_LOCKED);
            }
            state = self
                .changed
                .wait(state)
                .unwrap_or_else(|broken| broken.into_inner());
        };
        unsafe { give_as(target, &device, id)? };
        state.owner = Some(handle.0 as usize);
        Ok(())
    }
    fn OpenDeviceHandle(&self) -> Result<HANDLE> {
        let mut state = lock(&self.state);
        if state.device.is_none() {
            return fail(MF_E_DXGI_DEVICE_NOT_INITIALIZED);
        }
        state.next += 1;
        let handle = state.next;
        state.open.insert(handle);
        Ok(HANDLE(handle as *mut c_void))
    }
    fn ResetDevice(&self, device: Ref<IUnknown>, token: u32) -> Result<()> {
        if token != self.token {
            return fail(E_INVALIDARG);
        }
        let device = device.ok()?;
        device.cast::<windows::Win32::Graphics::Dxgi::IDXGIDevice>()?;
        let mut state = lock(&self.state);
        let open = std::mem::take(&mut state.open);
        state.old.extend(open);
        state.owner = None;
        let before = state.device.replace(device.clone());
        self.changed.notify_all();
        drop(state);
        drop(before);
        Ok(())
    }
    fn TestDevice(&self, handle: HANDLE) -> Result<()> {
        lock(&self.state).check(handle).map(|_| ())
    }
    fn UnlockDevice(&self, handle: HANDLE, _keeps: BOOL) -> Result<()> {
        let mut state = lock(&self.state);
        if state.owner == Some(handle.0 as usize) {
            state.owner = None;
            self.changed.notify_all();
        }
        Ok(())
    }
}

fn manager() -> (IMFDXGIDeviceManager, u32) {
    static NEXT: AtomicU32 = AtomicU32::new(1);
    let token = NEXT.fetch_add(1, Relaxed);
    (
        Manager {
            token,
            state: Mutex::default(),
            changed: Condvar::new(),
        }
        .into(),
        token,
    )
}

/// The Direct3D 11 device of a manager, if it is of those.
pub fn device_of(manager: &IUnknown) -> Option<ID3D11Device> {
    let manager: IMFDXGIDeviceManager = manager.cast().ok()?;
    // SAFETY: calls to objects.
    unsafe {
        let handle = manager.OpenDeviceHandle().ok()?;
        let mut device = std::ptr::null_mut();
        let result = manager.GetVideoService(handle, &ID3D11Device::IID, &mut device);
        let _ = manager.CloseDeviceHandle(handle);
        result.ok()?;
        Some(ID3D11Device::from_raw(device))
    }
}

fn dxgi_of(format: Format) -> Option<i32> {
    Some(match format {
        Format::Nv12 => 103,
        Format::P010 => 104,
        Format::Yuy2 => 107,
        Format::Rgb32 => 88,
        Format::Argb32 => 87,
        Format::Abgr32 => 28,
        _ => return None,
    })
}

fn shape(image: &Image, format: i32) -> D3D11_TEXTURE2D_DESC {
    D3D11_TEXTURE2D_DESC {
        Width: image.width as u32,
        Height: image.height as u32,
        MipLevels: 1,
        ArraySize: 1,
        Format: DXGI_FORMAT(format),
        SampleDesc: DXGI_SAMPLE_DESC {
            Count: 1,
            Quality: 0,
        },
        Usage: D3D11_USAGE_DEFAULT,
        BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32,
        ..Default::default()
    }
}

/// The same sample with its image in a texture. If the device cannot, it stays as it was.
pub fn to_texture(device: &ID3D11Device, sample: IMFSample, kind: &IMFMediaType) -> IMFSample {
    let make = || -> Result<IMFSample> {
        let image = Image::read(kind)?;
        let format = dxgi_of(image.format).ok_or(Error::from_hresult(MF_E_INVALIDMEDIATYPE))?;
        // SAFETY: calls to objects, and the data is there while the texture is being made.
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let size = [image.width, image.height];
            let make = |from: &Surface| -> Result<ID3D11Texture2D> {
                let mut upright = Vec::new();
                let from = match from.stride > 0 {
                    true => *from,
                    // The lines go from top to bottom.
                    false => {
                        upright.resize(image.format.size(size[0], size[1]), 0);
                        let whole = Surface::new(image.format, size[0], size[1], &upright);
                        let whole = whole.ok_or(Error::from_hresult(E_UNEXPECTED))?;
                        pixels::copy(from, &whole);
                        whole
                    }
                };
                let data = D3D11_SUBRESOURCE_DATA {
                    pSysMem: from.first.cast(),
                    SysMemPitch: from.stride as u32,
                    SysMemSlicePitch: 0,
                };
                let mut texture = None;
                let shape = shape(&image, format);
                device.CreateTexture2D(&shape, Some(&data), Some(&mut texture))?;
                texture.ok_or(Error::from_hresult(E_UNEXPECTED))
            };
            let texture = buffers::with_surface(&buffer, image.format, size, image.stride, make)??;
            let out = buffers::sample();
            sample.CopyAllItems(&out)?;
            out.AddBuffer(&buffers::texture(texture, 0)?)?;
            out.SetSampleTime(buffers::time_of(&sample))?;
            out.SetSampleDuration(buffers::duration_of(&sample))?;
            Ok(out)
        }
    };
    make().unwrap_or(sample)
}

// --- Samples already made ---

#[derive(Default)]
struct Pool {
    device: Option<Free<ID3D11Device>>,
    image: Option<Image>,
    most: usize,
    samples: Vec<Free<IMFSample>>,
}

#[implement(IMFVideoSampleAllocatorEx)]
#[derive(Default)]
struct Allocator(Mutex<Pool>);

impl Allocator {
    fn start(&self, most: u32, kind: Ref<IMFMediaType>) -> Result<()> {
        let image = Image::read(kind.ok()?)?;
        let mut pool = lock(&self.0);
        pool.image = Some(image);
        pool.most = most.max(1) as usize;
        pool.samples.clear();
        Ok(())
    }
}

impl IMFVideoSampleAllocator_Impl for Allocator_Impl {
    fn SetDirectXManager(&self, manager: Ref<IUnknown>) -> Result<()> {
        lock(&self.0).device = manager.as_ref().and_then(device_of).map(Free);
        Ok(())
    }
    fn UninitializeSampleAllocator(&self) -> Result<()> {
        let mut pool = lock(&self.0);
        pool.image = None;
        pool.samples.clear();
        Ok(())
    }
    fn InitializeSampleAllocator(&self, count: u32, kind: Ref<IMFMediaType>) -> Result<()> {
        self.start(count, kind)
    }
    fn AllocateSample(&self) -> Result<IMFSample> {
        let mut pool = lock(&self.0);
        let image = pool
            .image
            .ok_or(Error::from_hresult(MF_E_NOT_INITIALIZED))?;
        // One that nobody but this list has is free.
        let is_free = |sample: &Free<IMFSample>| {
            let raw = sample.0.as_raw();
            // SAFETY: a call to our object, which counts itself.
            unsafe {
                let table = *(raw as *const *const windows::core::IUnknown_Vtbl);
                ((*table).AddRef)(raw);
                ((*table).Release)(raw) == 1
            }
        };
        if let Some(sample) = pool.samples.iter().find(|sample| is_free(sample)) {
            return Ok(sample.0.clone());
        }
        if pool.samples.len() >= pool.most {
            return fail(MF_E_SAMPLEALLOCATOR_EMPTY);
        }
        let buffer = match (&pool.device, dxgi_of(image.format)) {
            (Some(device), Some(format)) => {
                let mut texture = None;
                // SAFETY: calls to objects.
                unsafe {
                    device
                        .0
                        .CreateTexture2D(&shape(&image, format), None, Some(&mut texture))?
                };
                buffers::texture(texture.ok_or(Error::from_hresult(E_UNEXPECTED))?, 0)?
            }
            _ => buffers::flat(image.width, image.height, image.format, false)?,
        };
        let sample = buffers::sample();
        // SAFETY: the same.
        unsafe { sample.AddBuffer(&buffer)? };
        pool.samples.push(Free(sample.clone()));
        Ok(sample)
    }
}

impl IMFVideoSampleAllocatorEx_Impl for Allocator_Impl {
    fn InitializeSampleAllocatorEx(
        &self,
        _first: u32,
        most: u32,
        _attributes: Ref<IMFAttributes>,
        kind: Ref<IMFMediaType>,
    ) -> Result<()> {
        self.start(most, kind)
    }
}

// --- The functions of the DLL ---

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateDXGIDeviceManager(
    token: *mut u32,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let (manager, own) = manager();
        unsafe {
            put(token, own);
            give(target, manager)
        }
    })
}

/// The one of the whole program, with how many are using it.
static SHARED: Mutex<Option<(Free<IMFDXGIDeviceManager>, u32, u32)>> = Mutex::new(None);

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFLockDXGIDeviceManager(
    token: *mut u32,
    target: *mut *mut c_void,
) -> HRESULT {
    guard(|| {
        let mut shared = lock(&SHARED);
        let shared = shared.get_or_insert_with(|| {
            let (manager, token) = manager();
            (Free(manager), token, 0)
        });
        shared.2 += 1;
        unsafe {
            put(token, shared.1);
            if target.is_null() {
                Ok(())
            } else {
                give(target, shared.0.0.clone())
            }
        }
    })
}

#[unsafe(no_mangle)]
pub extern "system" fn MFUnlockDXGIDeviceManager() -> HRESULT {
    let mut shared = lock(&SHARED);
    let is_last = shared.as_mut().is_some_and(|shared| {
        shared.2 = shared.2.saturating_sub(1);
        shared.2 == 0
    });
    let old = if is_last { shared.take() } else { None };
    drop(shared);
    drop(old);
    HRESULT(0)
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateVideoSampleAllocatorEx(
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    let own: IMFVideoSampleAllocatorEx = Allocator::default().into();
    guard(|| unsafe { give_as(target, &own, id) })
}

#[unsafe(no_mangle)]
pub unsafe extern "system" fn MFCreateVideoSampleAllocator(
    id: *const GUID,
    target: *mut *mut c_void,
) -> HRESULT {
    unsafe { MFCreateVideoSampleAllocatorEx(id, target) }
}

/// From Direct3D 9 formats, which are the same numbers, to those of DXGI, and back.
#[unsafe(no_mangle)]
pub extern "system" fn MFMapDX9FormatToDXGIFormat(format: u32) -> i32 {
    match format {
        21 => 87,
        22 => 88,
        23 => 85,
        32 => 28,
        _ => Format::from_guid(&format_guid(format))
            .and_then(dxgi_of)
            .unwrap_or(0),
    }
}

#[unsafe(no_mangle)]
pub extern "system" fn MFMapDXGIFormatToDX9Format(format: i32) -> u32 {
    let own = buffers::dxgi_format(format).map(|format| format.guid());
    own.and_then(|guid| format_number(&guid)).unwrap_or(0)
}

/// The manager that a program has put in some attributes.
pub fn device_in(list: &IMFAttributes, key: &GUID) -> Option<ID3D11Device> {
    device_of(&attributes::object::<IUnknown>(list, key)?)
}
